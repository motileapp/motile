//! How a message names a model: `model:<agent>/<model>`, as `model:claude-code/claude-opus-5-5`.
//! The clients show it as a chip, and the server tells the agent how to run it.

use std::ops::Range;

use crate::wire::Agent;

const PREFIX: &str = "model:";

/// The agent as a mention names it.
pub fn harness(agent: Agent) -> &'static str {
    match agent {
        Agent::Claude => "claude-code",
        Agent::Codex => "codex",
        Agent::Antigravity => "antigravity",
        Agent::OpenCode => "opencode",
    }
}

fn agent_of(harness_name: &str) -> Option<Agent> {
    [Agent::Claude, Agent::Codex, Agent::Antigravity, Agent::OpenCode]
        .into_iter()
        .find(|agent| harness(*agent) == harness_name)
}

/// What a message writes to name the model.
pub fn written(agent: Agent, model: &str) -> String {
    format!("{PREFIX}{}/{model}", harness(agent))
}

/// A model a text names, and where.
#[derive(Debug, PartialEq)]
pub struct Mention<'a> {
    pub range: Range<usize>,
    pub agent: Agent,
    pub model: &'a str,
}

/// The models `text` names, each `model:<agent>/<model>` at the start of a word, without the
/// sentence's punctuation after it.
pub fn mentions(text: &str) -> Vec<Mention<'_>> {
    text.match_indices(PREFIX)
        .filter_map(|(start, _)| {
            let before = text[..start].chars().next_back();
            if before.is_some_and(|character| !character.is_whitespace() && !"([\"'`".contains(character)) {
                return None;
            }
            let after = start + PREFIX.len();
            let (name, rest) = text[after..].split_once('/')?;
            let agent = agent_of(name)?;
            let word = rest.find(|character: char| character.is_whitespace() || "\"'`,".contains(character));
            let model = trimmed(&rest[..word.unwrap_or(rest.len())]);
            let end = after + name.len() + 1 + model.len();
            (!model.is_empty()).then_some(Mention { range: start..end, agent, model })
        })
        .collect()
}

/// The model without the punctuation that ends a sentence or closes what the text opened, which
/// keeps its own brackets, as `claude-opus-5-5[1m]`.
fn trimmed(model: &str) -> &str {
    let mut end = model.len();
    let mut open = Vec::new();
    for (at, character) in model.char_indices() {
        match character {
            '(' | '[' => open.push(character),
            ')' | ']' if open.pop() != Some(if character == ')' { '(' } else { '[' }) => {
                end = at;
                break;
            }
            _ => {}
        }
    }
    model[..end].trim_end_matches(['.', ';', ':', '!', '?'])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Vec<(&str, Agent, &str)> {
        mentions(text).into_iter().map(|mention| (&text[mention.range], mention.agent, mention.model)).collect()
    }

    #[test]
    fn a_mention_names_the_agent_and_the_model_without_the_sentence_around_it() {
        assert_eq!(
            found("Have model:claude-code/claude-opus-5-5 look, then model:codex/gpt-6.2-sol."),
            [
                ("model:claude-code/claude-opus-5-5", Agent::Claude, "claude-opus-5-5"),
                ("model:codex/gpt-6.2-sol", Agent::Codex, "gpt-6.2-sol"),
            ]
        );
        assert_eq!(
            found("(model:claude-code/claude-opus-5-5[1m])"),
            [("model:claude-code/claude-opus-5-5[1m]", Agent::Claude, "claude-opus-5-5[1m]")]
        );
        assert_eq!(
            found("\"model:antigravity/gemini-4-neon\","),
            [("model:antigravity/gemini-4-neon", Agent::Antigravity, "gemini-4-neon")]
        );
    }

    #[test]
    fn what_only_looks_like_a_mention_is_none() {
        assert!(found("a_model:claude-code/opus").is_empty());
        assert!(found("model:claude/claude-opus-5-5").is_empty());
        assert!(found("model:codex/").is_empty());
        assert!(found("model:").is_empty());
    }

    #[test]
    fn a_model_s_mention_is_written_with_its_agent() {
        assert_eq!(written(Agent::Claude, "claude-opus-5-5"), "model:claude-code/claude-opus-5-5");
        assert_eq!(written(Agent::Codex, "gpt-6.2-sol"), "model:codex/gpt-6.2-sol");
    }
}
