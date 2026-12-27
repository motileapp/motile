//! The models a message names: the `@` menu writes them, and the composer and the transcript show
//! them as chips with the agent's logo, which open a card of the model.

use motile_protocol::model_mentions::{Mention, harness};
use motile_protocol::wire::{Agent, ModelInfo};
use serde::{Deserialize, Serialize};

use crate::model_search;
use crate::render::rows::{ChipModel, SkillChip, short_model_name};
use crate::usage::agent_name;

const URL_PREFIX: &str = "motile://model/";
/// The most models the `@` menu lists.
const MODELS_LISTED: usize = 6;

/// A model one of the servers runs, which names its mentions' chips.
#[derive(Clone, PartialEq, Debug)]
pub struct KnownModel {
    pub agent: Agent,
    pub id: String,
    pub name: String,
    /// The ids of its context windows, which name it too.
    pub contexts: Vec<String>,
}

impl KnownModel {
    /// The models, each once, though several accounts list it.
    pub fn of<'a>(models: impl IntoIterator<Item = &'a ModelInfo>) -> Vec<Self> {
        let mut known: Vec<Self> = Vec::new();
        for model in models {
            if known.iter().any(|seen| seen.agent == model.agent && seen.id == model.id) {
                continue;
            }
            known.push(Self {
                agent: model.agent,
                id: model.id.clone(),
                name: model.name.clone(),
                contexts: model.contexts.iter().map(|context| context.model.clone()).collect(),
            });
        }
        known
    }

    fn named(&self, agent: Agent, id: &str) -> bool {
        self.agent == agent && (self.id == id || self.contexts.iter().any(|context| context == id))
    }
}

/// The address a model's chip opens its card with, which names the agent as the wire does.
pub fn url(agent: Agent, model: &str) -> String {
    let agent = match agent {
        Agent::Claude => "claude",
        Agent::Codex => "codex",
        Agent::Antigravity => "antigravity",
        Agent::OpenCode => "opencode",
    };
    format!("{URL_PREFIX}{agent}/{model}")
}

/// The model's chip at `range`, by its id until it is named.
pub fn chip(text: &str, mention: &Mention<'_>) -> SkillChip {
    SkillChip {
        start: crate::render::markdown::utf16_len(&text[..mention.range.start]),
        len: crate::render::markdown::utf16_len(&text[mention.range.clone()]),
        name: mention.model.to_string(),
        label: mention.model.to_string(),
        command: false,
        thread: None,
        file: None,
        quote: None,
        member: None,
        model: Some(ChipModel {
            agent: mention.agent,
            id: mention.model.to_string(),
            url: url(mention.agent, mention.model),
            written: text[mention.range.clone()].to_string(),
        }),
        server: None,
        attachment: None,
    }
}

/// Labels the models' chips with the names the servers give them. Returns whether one changed.
pub fn name(chips: &mut [SkillChip], models: &[KnownModel]) -> bool {
    let mut changed = false;
    for chip in chips {
        let Some(model) = &chip.model else { continue };
        let known = models.iter().find(|known| known.named(model.agent, &model.id));
        let label = known.map_or_else(|| model.id.clone(), |known| known.name.clone());
        if chip.label != label {
            chip.label = label;
            changed = true;
        }
    }
    changed
}

/// A model the `@` menu offers, and what picking it writes.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct MenuModel {
    pub agent: Agent,
    pub id: String,
    pub written: String,
}

/// The models whose names fit `query`, what follows the `@`, as many as the menu lists. A letter
/// alone fits none, which leaves the menu to the threads.
pub fn fitting<'a>(query: &str, models: &'a [KnownModel]) -> Vec<&'a KnownModel> {
    let spaced = query.replace([':', '/', '-'], " ");
    let words = model_search::words(&spaced);
    if words.concat().chars().count() < 2 {
        return Vec::new();
    }
    let fits = |model: &&KnownModel| {
        let short = short_model_name(&model.name).unwrap_or_default();
        model_search::matches(&words, &[&model.name, &short, &model.id, agent_name(model.agent), harness(model.agent)])
    };
    models.iter().filter(fits).take(MODELS_LISTED).collect()
}

#[cfg(test)]
mod tests {
    use motile_protocol::model_mentions::mentions;

    use super::*;

    fn known(agent: Agent, id: &str, name: &str) -> KnownModel {
        KnownModel { agent, id: id.into(), name: name.into(), contexts: Vec::new() }
    }

    fn models() -> Vec<KnownModel> {
        vec![
            KnownModel {
                contexts: vec!["claude-opus-5-5[1m]".into()],
                ..known(Agent::Claude, "claude-opus-5-5", "Claude Opus 5.5")
            },
            known(Agent::Claude, "claude-sonnet-5-5", "Claude Sonnet 5.5"),
            known(Agent::Codex, "gpt-6.2-sol", "GPT-6.2-Sol"),
            known(Agent::Antigravity, "gemini-4-neon", "Gemini 4 Neon"),
        ]
    }

    #[test]
    fn its_chip_is_named_by_the_server_or_keeps_the_id() {
        let text = "ask model:claude-code/claude-opus-5-5[1m] and model:codex/gpt-9";
        let mut chips: Vec<SkillChip> = mentions(text).iter().map(|mention| chip(text, mention)).collect();
        assert_eq!((chips[0].start, chips[0].len), (4, 37));
        assert!(name(&mut chips, &models()));
        let labels: Vec<&str> = chips.iter().map(|chip| chip.label.as_str()).collect();
        assert_eq!(labels, ["Claude Opus 5.5", "gpt-9"]);
        assert_eq!(chips[0].model.as_ref().unwrap().url, "motile://model/claude/claude-opus-5-5[1m]");
        assert!(!name(&mut chips, &models()));
    }

    #[test]
    fn the_menu_offers_the_models_whose_names_fit_once_two_letters_are_typed() {
        let models = models();
        let ids = |query: &str| fitting(query, &models).into_iter().map(|model| model.id.as_str()).collect::<Vec<_>>();
        assert!(ids("").is_empty());
        assert!(ids("o").is_empty());
        assert_eq!(ids("op"), ["claude-opus-5-5"]);
        assert_eq!(ids("claude"), ["claude-opus-5-5", "claude-sonnet-5-5"]);
        assert_eq!(ids("gpt-6"), ["gpt-6.2-sol"]);
        assert_eq!(ids("codex"), ["gpt-6.2-sol"]);
        assert_eq!(ids("gemini:neon"), ["gemini-4-neon"]);
        assert!(ids("haiku").is_empty());
    }
}
