//! The agents' models by their ids: the name of one no account lists any more, and the newer one
//! that what ran it goes on with.

use std::cmp::Reverse;

use crate::wire::{Agent, AgentAccount, HandoffEnd, ModelContext, ModelInfo};

/// The suffix with which an older Claude Code lists a model with the larger context window.
pub const LARGE_CONTEXT: &str = "[1m]";
const THOUSAND: u64 = 1_000;
const MILLION: u64 = 1_000_000;
/// A number this long in an id is the date of its release.
const DATE_DIGITS: usize = 8;

/// The id without the context window it asks for, and that window in tokens: `gpt-6.3-astra` and
/// 872,000 for `gpt-6.3-astra[872k]`.
pub fn split_window(id: &str) -> (&str, Option<u64>) {
    let asked = id.strip_suffix(']').and_then(|id| id.rsplit_once('['));
    match asked.and_then(|(model, label)| Some((model, window_of_label(label)?))) {
        Some((model, window)) => (model, Some(window)),
        None => (id, None),
    }
}

/// "1M", "872k".
fn window_label(tokens: u64) -> String {
    if tokens >= MILLION && tokens.is_multiple_of(MILLION) {
        return format!("{}M", tokens / MILLION);
    }
    format!("{}k", tokens / THOUSAND)
}

fn window_of_label(label: &str) -> Option<u64> {
    let label = label.to_ascii_lowercase();
    let (count, unit) = match label.strip_suffix('m') {
        Some(count) => (count, MILLION),
        None => (label.strip_suffix('k')?, THOUSAND),
    };
    count.parse::<u64>().ok()?.checked_mul(unit)
}

impl ModelContext {
    /// How many tokens it holds, as its label says.
    pub fn window(&self) -> Option<u64> {
        window_of_label(&self.label)
    }
}

/// The context windows of `sizes` to choose from for the model that `id` runs with `default` of
/// them, the smallest first. Empty when there is no choice.
pub fn contexts(id: &str, default: u64, sizes: &[u64]) -> Vec<ModelContext> {
    let mut sizes = [sizes, &[default]].concat();
    sizes.sort_unstable();
    sizes.dedup();
    if sizes.len() < 2 {
        return Vec::new();
    }
    let context = |size: u64| {
        let label = window_label(size);
        let asked = format!("{}[{}]", split_window(id).0, label.to_ascii_lowercase());
        let model = if size == default { id.to_string() } else { asked };
        ModelContext { label, model, default: size == default }
    };
    sizes.into_iter().map(context).collect()
}

/// "Claude Opus 5.5" for `claude-opus-5-5`, with a date like `20251001` at the end left off.
pub fn claude_name(id: &str) -> String {
    let mut parts = id.strip_prefix("claude-").unwrap_or(id).split('-');
    let family = capitalized(parts.next().unwrap_or_default());
    let version: Vec<&str> = parts.filter(|part| !is_date(part) && is_number(part)).collect();
    if version.is_empty() {
        return format!("Claude {family}");
    }
    format!("Claude {family} {}", version.join("."))
}

/// The name of a model from its id alone: "Claude Opus 5.5", "GPT-6.1-Sol", "Gemini 4 Neon". An
/// OpenCode id starts with its provider, which the name leaves out.
pub fn name(id: &str) -> String {
    let id = id.rsplit('/').next().unwrap_or(id);
    let (id, _) = split_window(id);
    if id.starts_with("claude-") {
        return claude_name(id);
    }
    if let Some(rest) = id.strip_prefix("gpt-") {
        return format!("GPT-{}", rest.split('-').map(capitalized).collect::<Vec<_>>().join("-"));
    }
    id.split('-').map(capitalized).collect::<Vec<_>>().join(" ")
}

/// Whether `id` names the model, under its own id or one of its context windows'.
pub fn is_named(model: &ModelInfo, id: &str) -> bool {
    model.id == id || model.contexts.iter().any(|context| context.model == id)
}

/// The newest model of the family of `id` among `listed`, what one account runs, once the account
/// doesn't list `id` any more. `None` while it does, when it lists no newer one, or for an alias
/// like `opus`, which its agent runs the newest of by itself. One that is only no longer listed
/// apart for its larger context window goes on as itself.
pub fn successor<'a>(id: &str, listed: &[&'a ModelInfo]) -> Option<&'a ModelInfo> {
    if listed.iter().any(|model| is_named(model, id)) {
        return None;
    }
    let large = id.strip_suffix(LARGE_CONTEXT);
    if let Some(same) = listed.iter().copied().find(|model| Some(model.id.as_str()) == large) {
        return Some(same);
    }
    let old = Lineage::of(id);
    if old.version.is_empty() {
        return None;
    }
    let newer = listed.iter().copied().filter(|model| {
        let lineage = Lineage::of(&model.id);
        lineage.family == old.family && lineage.version > old.version
    });
    newer.max_by_key(|model| Lineage::of(&model.id).version)
}

/// The newest model among `listed` with `family` as a word of its id, "sonnet" or "sol". A plain
/// one goes before a variant, as `gpt-6.2-sol` before `gpt-6.2-sol-healthcare`.
pub fn newest_of_family<'a>(family: &str, listed: &[&'a ModelInfo]) -> Option<&'a ModelInfo> {
    let is_of_family = |model: &&ModelInfo| {
        let mut words = model.id.split(|character: char| !character.is_ascii_alphanumeric());
        words.any(|word| word.eq_ignore_ascii_case(family))
    };
    let of_family = listed.iter().copied().filter(is_of_family);
    of_family.min_by_key(|model| {
        let lineage = Lineage::of(&model.id);
        (lineage.family.len(), Reverse(lineage.version))
    })
}

/// What the agent is told to run to go on from `id` with `model`: with the context window `id`
/// asked for or the closest to it, or else the one the model runs with by default.
pub fn continued(id: &str, model: &ModelInfo) -> String {
    let contexts = model.contexts.iter();
    let same = match split_window(id).1 {
        Some(asked) => contexts.min_by_key(|context| context.window().map_or(u64::MAX, |size| size.abs_diff(asked))),
        None => contexts.into_iter().find(|context| context.model == model.id),
    };
    let context = same.or_else(|| model.contexts.iter().find(|context| context.default));
    context.map_or_else(|| model.id.clone(), |context| context.model.clone())
}

/// What an id says of its model: the words that stay from one version to the next, and the version.
struct Lineage<'a> {
    family: Vec<&'a str>,
    version: Vec<u32>,
}

impl<'a> Lineage<'a> {
    fn of(id: &'a str) -> Self {
        let (id, _) = split_window(id);
        let id = id.strip_prefix("claude-").unwrap_or(id);
        let (numbers, family): (Vec<&str>, Vec<&str>) = id.split('-').partition(|part| is_number(part));
        let numbers = numbers.into_iter().filter(|part| !is_date(part));
        Self { family, version: numbers.flat_map(|part| part.split('.')).filter_map(|n| n.parse().ok()).collect() }
    }
}

/// `5`, `6.1`, `20251001`.
fn is_number(part: &str) -> bool {
    part.starts_with(|first: char| first.is_ascii_digit())
        && part.bytes().all(|byte| byte.is_ascii_digit() || byte == b'.')
}

fn is_date(part: &str) -> bool {
    part.len() >= DATE_DIGITS && is_number(part)
}

fn capitalized(word: &str) -> String {
    let mut letters = word.chars();
    letters.next().map(|first| first.to_ascii_uppercase()).into_iter().chain(letters).collect()
}

/// The model's name as a server lists it. An agent names a model it runs with its whole id, which
/// can end in a date or the size of its context.
pub fn listed_name(models: &[ModelInfo], agent: Agent, model: &str) -> Option<String> {
    let listed = |id: &str| models.iter().find(|listed| listed.agent == agent && listed.id == id);
    let base = model.split('[').next().unwrap_or(model);
    let undated = base.rsplit_once('-').filter(|(_, date)| date.len() == 8).map_or(base, |(undated, _)| undated);
    let found = [model, base, undated].into_iter().find_map(listed).map(|listed| listed.name.clone());
    found.or_else(|| (agent == Agent::Claude && model.starts_with("claude-")).then(|| claude_name(undated)))
}

/// One side of a handoff on a server with these accounts and models: the account is named where its
/// agent has more than one.
pub fn handoff_end(
    accounts: &[AgentAccount],
    models: &[ModelInfo],
    agent: Agent,
    model: Option<String>,
    account: Option<&str>,
) -> HandoffEnd {
    let name = model.as_deref().and_then(|model| listed_name(models, agent, model));
    let of_agent = || accounts.iter().filter(|kept| kept.agent == agent);
    let used = of_agent().find(|kept| Some(kept.id.as_str()) == account);
    let several = of_agent().count() > 1;
    let named = used.filter(|used| several && (!used.gateway || used.pin.is_some()));
    HandoffEnd {
        agent,
        model,
        name,
        account: named.map(|kept| kept.name.clone()),
        gateway: used.is_some_and(|used| used.gateway),
        pinned: used.is_some_and(|used| used.pin.is_some()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::wire::{Agent, ModelContext};

    fn model(id: &str, contexts: &[(&str, bool)]) -> ModelInfo {
        let context = |(model, default): &(&str, bool)| ModelContext {
            label: if model.ends_with(LARGE_CONTEXT) { "1M" } else { "200k" }.into(),
            model: model.to_string(),
            default: *default,
        };
        ModelInfo {
            id: id.into(),
            name: name(id),
            agent: Agent::Claude,
            account: String::new(),
            efforts: Vec::new(),
            default_effort: None,
            contexts: contexts.iter().map(context).collect(),
            provider: None,
        }
    }

    fn after(id: &str, listed: &[&str]) -> Option<String> {
        let listed: Vec<ModelInfo> = listed.iter().map(|id| model(id, &[])).collect();
        successor(id, &listed.iter().collect::<Vec<_>>()).map(|model| model.id.clone())
    }

    #[test]
    fn a_model_is_named_by_its_id() {
        assert_eq!(name("claude-opus-5-5"), "Claude Opus 5.5");
        assert_eq!(name("claude-opus-5-5[1m]"), "Claude Opus 5.5");
        assert_eq!(name("claude-haiku-4-5-20251001"), "Claude Haiku 4.5");
        assert_eq!(name("gpt-6.1-sol"), "GPT-6.1-Sol");
        assert_eq!(name("gpt-5.5"), "GPT-5.5");
        assert_eq!(name("gemini-4-neon"), "Gemini 4 Neon");
        assert_eq!(name("opus"), "Opus");
        assert_eq!(name("openai/gpt-6.1-sol"), "GPT-6.1-Sol");
    }

    #[test]
    fn a_model_that_left_the_list_goes_on_as_the_newest_of_its_family() {
        let claude = ["claude-opus-5-6", "claude-sonnet-5-6", "claude-haiku-5-5"];
        assert_eq!(after("claude-opus-5-5", &claude).as_deref(), Some("claude-opus-5-6"));
        assert_eq!(after("claude-sonnet-5-5[1m]", &claude).as_deref(), Some("claude-sonnet-5-6"));
        assert_eq!(after("claude-haiku-4-5-20251001", &claude).as_deref(), Some("claude-haiku-5-5"));
        let several = ["claude-opus-5-9", "claude-opus-5-10", "claude-opus-5-6"];
        assert_eq!(after("claude-opus-5-5", &several).as_deref(), Some("claude-opus-5-10"));
        let codex = ["gpt-6.3-astra", "gpt-6.2-sol", "gpt-6-luna", "gpt-5.6"];
        assert_eq!(after("gpt-6.1-sol", &codex).as_deref(), Some("gpt-6.2-sol"));
        assert_eq!(after("gpt-5.5", &codex).as_deref(), Some("gpt-5.6"));
        let opencode = ["openrouter/gpt-6.3", "openai/gpt-6.2"];
        assert_eq!(after("openai/gpt-6.1", &opencode).as_deref(), Some("openai/gpt-6.2"), "of the same provider");
    }

    #[test]
    fn a_model_stays_while_it_is_listed_or_nothing_newer_of_its_family_is() {
        assert_eq!(after("gpt-6.1-sol", &["gpt-6.2-sol", "gpt-6.1-sol"]), None);
        assert_eq!(after("claude-opus-5-5", &["claude-opus-4-8", "claude-sonnet-5-6"]), None);
        assert_eq!(after("claude-opus-5-5", &[]), None);
        assert_eq!(after("opus", &["claude-opus-5-6"]), None);
        let both = model("claude-opus-5-5", &[("claude-opus-5-5", false), ("claude-opus-5-5[1m]", true)]);
        let newer = model("claude-opus-5-6", &[]);
        assert_eq!(successor("claude-opus-5-5[1m]", &[&both, &newer]), None);
    }

    #[test]
    fn the_newest_of_a_family_is_found_by_its_version() {
        let newest = |family: &str, listed: &[&str]| {
            let listed: Vec<ModelInfo> = listed.iter().map(|id| model(id, &[])).collect();
            newest_of_family(family, &listed.iter().collect::<Vec<_>>()).map(|model| model.id.clone())
        };
        let sol = ["gpt-6.2-sol", "gpt-6.10-sol", "gpt-6.11-sol-healthcare", "gpt-7-astra"];
        assert_eq!(newest("sol", &sol).as_deref(), Some("gpt-6.10-sol"));
        assert_eq!(
            newest("sonnet", &["claude-sonnet-4-20250514", "claude-sonnet-4-5"]).as_deref(),
            Some("claude-sonnet-4-5")
        );
        assert_eq!(newest("mini", &["gemini-4-pro"]), None);
    }

    #[test]
    fn a_model_goes_on_with_the_context_window_it_had() {
        let both = model("claude-opus-5-6", &[("claude-opus-5-6", false), ("claude-opus-5-6[1m]", true)]);
        assert_eq!(continued("claude-opus-5-5[1m]", &both), "claude-opus-5-6[1m]");
        assert_eq!(continued("claude-opus-5-5", &both), "claude-opus-5-6");
        assert_eq!(continued("claude-opus-5-5[1m]", &model("claude-opus-5-6", &[])), "claude-opus-5-6");
        let large = model("claude-opus-5-6", &[("claude-opus-5-6[1m]", true)]);
        assert_eq!(continued("claude-opus-5-5", &large), "claude-opus-5-6[1m]");
        let sized = |id: &str, default: u64, size: u64| {
            let contexts = contexts(id, default, &[size]);
            ModelInfo { contexts, ..model(id, &[]) }
        };
        let opus = sized("claude-opus-5-6", 1_000_000, 200_000);
        assert_eq!(continued("claude-opus-5-5[200k]", &opus), "claude-opus-5-6[200k]");
        assert_eq!(continued("claude-opus-5-5[1m]", &opus), "claude-opus-5-6");
        assert_eq!(continued("claude-opus-5-5", &opus), "claude-opus-5-6");
        let astra = sized("gpt-6.4-astra", 272_000, 1_000_000);
        assert_eq!(continued("gpt-6.3-astra[872k]", &astra), "gpt-6.4-astra[1m]", "the closest to it");
    }

    #[test]
    fn a_larger_window_no_longer_listed_apart_goes_on_as_the_model_itself() {
        assert_eq!(after("claude-opus-5-6[1m]", &["claude-opus-5-6"]).as_deref(), Some("claude-opus-5-6"));
        assert_eq!(after("gpt-6.3-astra[872k]", &["gpt-6.3-astra"]), None, "its windows may only be unknown for now");
    }

    #[test]
    fn an_id_says_the_context_window_it_asks_for() {
        assert_eq!(split_window("gpt-6.3-astra[872k]"), ("gpt-6.3-astra", Some(872_000)));
        assert_eq!(split_window("claude-opus-5-5[1m]"), ("claude-opus-5-5", Some(1_000_000)));
        assert_eq!(split_window("claude-opus-5-6"), ("claude-opus-5-6", None));
        assert_eq!(split_window("made/up[beta]"), ("made/up[beta]", None));
    }
}
