//! What an agent is given for a message: the user's own words, apart from what Motile tells with them.

use motile_protocol::skills::{is_name, mentions, opens_with_goal};
use motile_protocol::wire::{Agent, SkillMention};
use serde_json::{Value, json};

use super::COMPACT;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Prompt {
    before: String,
    /// The user's own words, the only ones that can run a command.
    text: String,
    after: String,
    /// The goal of the thread that its new session doesn't have yet.
    goal: Option<String>,
}

impl From<String> for Prompt {
    fn from(text: String) -> Self {
        Self { text, ..Self::default() }
    }
}

impl From<&str> for Prompt {
    fn from(text: &str) -> Self {
        text.to_string().into()
    }
}

impl Prompt {
    /// The user's `text`, in `told`, which is that text with what they are told of it after it.
    pub fn told(text: &str, told: String) -> Self {
        match told.strip_prefix(text) {
            Some(after) => Self { after: after.to_string(), ..text.into() },
            None => told.into(),
        }
    }

    /// Several messages as one. Only the last can run a command.
    pub fn joined(prompts: Vec<Prompt>) -> Self {
        let mut prompts = prompts.into_iter().rev();
        let last = prompts.next().unwrap_or_default();
        prompts.fold(last, |joined, earlier| joined.after_note(&earlier.whole()))
    }

    pub fn after_note(self, note: &str) -> Self {
        self.after_words(&format!("{note}\n\n"))
    }

    /// The prompt right after `words`.
    pub fn after_words(self, words: &str) -> Self {
        Self { before: format!("{words}{}", self.before), ..self }
    }

    pub fn with_goal(self, goal: String) -> Self {
        Self { goal: Some(goal), ..self }
    }

    pub fn whole(&self) -> String {
        format!("{}{}{}", self.before, self.text, self.after)
    }

    /// Whether `agent` only takes it as it is, with nothing told before it. Claude Code is told what
    /// comes with a command in a part of its own.
    pub fn stands_alone(&self, agent: Agent) -> bool {
        self.text == COMPACT || (agent != Agent::Claude && self.text.starts_with('/'))
    }

    /// Where the words start that Claude Code runs as a command, with all that follows as its arguments:
    /// the goal or another command the message opens with, or else the last skill it names.
    fn command_start(&self, skills: &[SkillMention]) -> Option<usize> {
        let opening = self.text.len() - self.text.trim_start().len();
        if opens_with_goal(&self.text) {
            return Some(opening);
        }
        let last = mentions(&self.text).into_iter().rfind(|(_, name)| is_known(name, skills));
        if let Some((range, _)) = last {
            return Some(range.start);
        }
        let first_word = self.text.split_whitespace().next()?;
        first_word.strip_prefix('/').is_some_and(is_name).then_some(opening)
    }

    /// What Claude Code is given: the command it runs is a part of its own, after everything else, so
    /// that its arguments are only the user's words. The other skills are named as commands for the
    /// model to run.
    pub fn claude_content(&self, skills: &[SkillMention]) -> Value {
        let Some(start) = self.command_start(skills) else {
            return match &self.goal {
                Some(goal) => parts([self.whole().trim(), &format!("/{} {goal}", motile_protocol::skills::GOAL)]),
                None => json!(self.whole()),
            };
        };
        let mut text = self.text.clone();
        for (range, _) in mentions(&self.text).iter().filter(|(_, name)| is_known(name, skills)) {
            text.replace_range(range.start..range.start + 1, "/");
        }
        text.replace_range(start..start + 1, "/");
        let (words, command) = text.split_at(start);
        let rest = format!("{}{}{}", self.before, words.trim_end(), self.after);
        parts([rest.trim(), command.trim()])
    }
}

fn is_known(name: &str, skills: &[SkillMention]) -> bool {
    skills.iter().any(|skill| skill.name == name)
}

fn parts([rest, command]: [&str; 2]) -> Value {
    if rest.is_empty() {
        return json!(command);
    }
    json!([{"type": "text", "text": rest}, {"type": "text", "text": command}])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn known(names: &[&str]) -> Vec<SkillMention> {
        names.iter().map(|name| SkillMention { name: name.to_string(), label: name.to_string() }).collect()
    }

    fn content(prompt: Prompt, skills: &[&str]) -> Vec<String> {
        match prompt.claude_content(&known(skills)) {
            Value::String(text) => vec![text],
            parts => parts.as_array().unwrap().iter().map(|part| part["text"].as_str().unwrap().to_string()).collect(),
        }
    }

    #[test]
    fn claude_code_runs_the_last_skill_with_the_rest_and_is_told_of_the_others() {
        let skills = ["review", "ship-it", "3dprint"];
        let both = content("first $review this, then $ship-it all of it".into(), &skills);
        assert_eq!(both, ["first /review this, then", "/ship-it all of it"]);
        assert_eq!(content("$ship-it".into(), &skills), ["/ship-it"]);
        assert_eq!(content("$3dprint a mount".into(), &skills), ["/3dprint a mount"]);
        assert_eq!(content("costs $HOME".into(), &skills), ["costs $HOME"]);
        assert_eq!(content("/Users/me/a.png is it".into(), &skills), ["/Users/me/a.png is it"], "a path");
    }

    #[test]
    fn a_command_is_only_given_the_user_s_own_words() {
        let told =
            |text: &str| Prompt::told(text, format!("{text}\nm:codex/gpt names a model.\n\nAttached files:\n- a.png"));
        let notes = "m:codex/gpt names a model.\n\nAttached files:\n- a.png";
        assert_eq!(content(told("$goal is clear\nm:codex/gpt"), &["goal"]), [notes, "/goal is clear\nm:codex/gpt"]);
        assert_eq!(content(told("/goal is clear"), &[]), [notes, "/goal is clear"]);
        assert_eq!(
            content(told("look, then $review it"), &["review"]),
            [&format!("look, then\n{notes}"), "/review it"]
        );
        assert_eq!(content(told("just look"), &["review"]), [format!("just look\n{notes}")]);
    }

    #[test]
    fn what_comes_before_the_user_s_words_runs_nothing() {
        let after = |text: &str| Prompt::from(text).after_words("[Earlier user]\n$review it\n\nUser message:\n");
        assert_eq!(content(after("go on"), &["review"]), ["[Earlier user]\n$review it\n\nUser message:\ngo on"]);
        assert_eq!(content(after("$ship-it"), &["review", "ship-it"]).last().unwrap(), "/ship-it");
        let several = Prompt::joined(vec!["$review one".into(), "two".into(), "$review three".into()]);
        assert_eq!(content(several, &["review"]), ["$review one\n\ntwo", "/review three"]);
    }

    #[test]
    fn a_goal_that_opens_the_message_takes_all_of_it() {
        let skills = ["goal", "review"];
        assert_eq!(content("$goal it is green after $review".into(), &skills), ["/goal it is green after /review"]);
        assert_eq!(content("/goal green after $review".into(), &skills), ["/goal green after /review"]);
        assert_eq!(content("reach my $goal".into(), &skills), ["reach my $goal"]);
    }

    #[test]
    fn a_new_session_is_given_the_thread_s_goal_unless_the_message_runs_a_command() {
        let with_goal = |text: &str| Prompt::from(text).with_goal("all green".into());
        assert_eq!(content(with_goal("go on"), &["review"]), ["go on", "/goal all green"]);
        assert_eq!(content(with_goal("$review it"), &["review"]), ["/review it"]);
    }
}
