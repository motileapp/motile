//! A thread's goal as the line at the end of its transcript shows it.

use motile_protocol::wire::{Goal, GoalState};
use serde::Serialize;

use crate::render::rows::skill_chips;
use crate::skills::Named;
use crate::{bot_mentions, model_mentions, server_mentions};

#[derive(Serialize, Clone, PartialEq, Debug)]
pub struct GoalView {
    pub state: GoalState,
    /// "Pursuing goal" while the agent works, "Goal set" while it doesn't, "Goal met", "Goal can't be met".
    pub title: &'static str,
    /// The goal on one line, with what it names by its name, or why it can't be met.
    pub text: String,
    /// All of the goal, and what the last check found.
    pub detail: String,
    /// The button that clears it or puts it away.
    pub action: &'static str,
    pub action_help: &'static str,
    /// What clearing it does, which the user is asked about first. `None` once it ended.
    pub consequence: Option<&'static str>,
}

pub fn view(goal: &Goal, named: &Named, running: bool, monitoring: bool) -> GoalView {
    let whole = with_names(&goal.text, named);
    let reason = goal.reason.as_deref().map(str::trim).filter(|reason| !reason.is_empty());
    let title = match (goal.state, running) {
        (GoalState::Active, true) => "Pursuing goal",
        (GoalState::Active, false) => "Goal set",
        (GoalState::Met, _) => "Goal met",
        (GoalState::Failed, _) => "Goal can't be met",
    };
    let (action, action_help) = match (goal.is_active(), running || monitoring) {
        (true, true) => ("Clear", "Clear the goal and stop the agent"),
        (true, false) => ("Clear", "Clear the goal"),
        (false, _) => ("Dismiss", "Put the goal away"),
    };
    let consequence = goal.is_active().then_some(match (running, monitoring) {
        (true, _) => "The agent stops what it is doing. What it did so far stays.",
        (false, true) => "The agent stops monitoring. What it did so far stays.",
        (false, false) => "The agent no longer works towards it. What it did so far stays.",
    });
    let detail = match reason {
        Some(reason) => format!("{whole}\n\n{reason}"),
        None => whole.clone(),
    };
    let shown = reason.filter(|_| goal.state == GoalState::Failed).unwrap_or(&whole);
    let text = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    GoalView { state: goal.state, title, text, detail, action, action_help, consequence }
}

/// `text` with its chips as the words they show.
fn with_names(text: &str, named: &Named) -> String {
    let mut chips = skill_chips(text, &[]);
    model_mentions::name(&mut chips, &named.models);
    server_mentions::name(&mut chips, &named.servers);
    bot_mentions::name(&mut chips, &named.bots);
    let units: Vec<u16> = text.encode_utf16().collect();
    let mut shown = String::new();
    let mut at = 0;
    for chip in chips {
        let (start, end) = (chip.start as usize, (chip.start + chip.len) as usize);
        if start < at {
            continue;
        }
        shown.push_str(&String::from_utf16_lossy(&units[at..start]));
        shown.push_str(&chip.label);
        at = end;
    }
    shown.push_str(&String::from_utf16_lossy(&units[at..]));
    shown
}

#[cfg(test)]
mod tests {
    use motile_protocol::wire::Agent;

    use super::*;
    use crate::model_mentions::KnownModel;

    #[test]
    fn a_goal_reads_on_one_line_with_its_models_by_name_and_says_what_its_button_does() {
        let astra = KnownModel {
            agent: Agent::Codex,
            id: "gpt-6.3-astra".into(),
            name: "GPT-6.3-Astra".into(),
            contexts: Vec::new(),
        };
        let named = Named { models: vec![astra], ..Named::default() };
        let mut goal = Goal {
            text: "é is clear to\nmodel:codex/gpt-6.3-astra, too".into(),
            state: GoalState::Active,
            reason: None,
        };
        let shown = view(&goal, &named, true, false);
        assert_eq!((shown.title, shown.text.as_str()), ("Pursuing goal", "é is clear to GPT-6.3-Astra, too"));
        assert_eq!((shown.action, shown.action_help), ("Clear", "Clear the goal and stop the agent"));
        assert_eq!(shown.consequence, Some("The agent stops what it is doing. What it did so far stays."));
        let shown = view(&goal, &named, false, true);
        assert_eq!(shown.action_help, "Clear the goal and stop the agent");
        assert_eq!(shown.consequence, Some("The agent stops monitoring. What it did so far stays."));
        let shown = view(&goal, &named, false, false);
        assert_eq!((shown.title, shown.action_help), ("Goal set", "Clear the goal"));
        assert_eq!(shown.consequence, Some("The agent no longer works towards it. What it did so far stays."));

        goal = Goal { state: GoalState::Failed, reason: Some("It never will be.".into()), ..goal };
        let shown = view(&goal, &named, false, false);
        assert_eq!((shown.title, shown.action, shown.consequence), ("Goal can't be met", "Dismiss", None));
        assert_eq!(shown.text, "It never will be.");
        assert_eq!(shown.detail, "é is clear to\nGPT-6.3-Astra, too\n\nIt never will be.");
    }
}
