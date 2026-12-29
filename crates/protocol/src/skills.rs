//! How a message names the skills it starts: `$name`, at the start of a word. The server finds
//! them to have the agent run them, and the clients to show them.

use std::ops::Range;

/// The command that sets Claude Code's goal. All that follows it is the goal, so it only counts as a
/// message's first word.
pub const GOAL: &str = "goal";

/// Whether `text` starts with the command that sets a goal.
pub fn opens_with_goal(text: &str) -> bool {
    let name = text.trim_start().strip_prefix(['/', '$']).and_then(|rest| rest.split_whitespace().next());
    name == Some(GOAL)
}

/// The `$name`s in `text`, each with its byte range, the `$` included. A name has a letter, and
/// `$20` or `$1e6` is money, not a skill, but `$3dprint` is one.
pub fn mentions(text: &str) -> Vec<(Range<usize>, &str)> {
    let mut found = Vec::new();
    let mut previous = None;
    for (start, character) in text.char_indices() {
        let at_word_start = previous.is_none_or(char::is_whitespace);
        previous = Some(character);
        if character != '$' || !at_word_start {
            continue;
        }
        let rest = &text[start + 1..];
        let length = rest.find(|character| !is_name_character(character)).unwrap_or(rest.len());
        let name = rest[..length].trim_end_matches([':', '-']);
        let misplaced_goal = name == GOAL && !text[..start].trim().is_empty();
        if is_name(name) && !misplaced_goal {
            found.push((start..start + 1 + name.len(), name));
        }
    }
    found
}

/// Whether `name` can follow a `$`.
pub fn is_name(name: &str) -> bool {
    let number = name.starts_with(|character: char| character.is_ascii_digit()) && name.parse::<f64>().is_ok();
    name.chars().all(is_name_character) && name.chars().any(|character| character.is_alphabetic()) && !number
}

pub fn is_name_character(character: char) -> bool {
    character.is_alphanumeric() || matches!(character, '-' | '_' | ':')
}

/// Who answers a group chat's message. An @mention chooses who answers; a skill, what they can do.
#[derive(Debug, PartialEq)]
pub enum Answering<'a> {
    /// Every member in turn: it names no member and no skill a member has.
    Everyone,
    /// The members it @mentions.
    Mentioned(Vec<&'a str>),
    /// The members that have every skill it names.
    Skilled(Vec<&'a str>),
    /// No member has every skill it names, which are these.
    Unmet(Vec<String>),
}

/// Who answers `text` among `members`, by id and name, where `has` says whether a member has a
/// skill.
pub fn answering<'a>(text: &str, members: &'a [(String, String)], has: impl Fn(&str, &str) -> bool) -> Answering<'a> {
    let named = crate::wire::mentioned(text, members);
    if !named.is_empty() {
        return Answering::Mentioned(named);
    }
    let skills = member_skills(text, members, &has);
    if skills.is_empty() {
        return Answering::Everyone;
    }
    let skilled: Vec<&str> = members
        .iter()
        .map(|(bot_id, _)| bot_id.as_str())
        .filter(|bot_id| skills.iter().all(|skill| has(bot_id, skill)))
        .collect();
    match skilled.is_empty() {
        true => Answering::Unmet(skills.into_iter().map(str::to_string).collect()),
        false => Answering::Skilled(skilled),
    }
}

/// The skills `text` names that a member has, each once, in the order it names them.
pub fn member_skills<'t>(
    text: &'t str,
    members: &[(String, String)],
    has: impl Fn(&str, &str) -> bool,
) -> Vec<&'t str> {
    let mut skills: Vec<&str> = Vec::new();
    for (_, name) in mentions(text) {
        if !skills.contains(&name) && members.iter().any(|(bot_id, _)| has(bot_id, name)) {
            skills.push(name);
        }
    }
    skills
}

/// Why a message naming `skills` that no member has all of goes to no one.
pub fn unmet_text(skills: &[String]) -> String {
    let named: Vec<String> = skills.iter().map(|skill| format!("${skill}")).collect();
    match named.as_slice() {
        [one] => format!("No bot here has {one}"),
        [one, other] => format!("No bot here has both {one} and {other}"),
        _ => format!("No bot here has all of {}", crate::wire::members_title(&named).replace(" & ", " and ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn names(text: &str) -> Vec<&str> {
        mentions(text).into_iter().map(|(_, name)| name).collect()
    }

    #[test]
    fn a_mention_starts_a_word_and_ends_where_a_name_cannot_go_on() {
        assert_eq!(names("$ship-it now, then $review: and $plugin:docs."), ["ship-it", "review", "plugin:docs"]);
        assert_eq!(names("costs $20 or $1e6, a$b, $-, $"), Vec::<&str>::new());
        assert_eq!(mentions("go $ship-it")[0].0, 3..11);
    }

    #[test]
    fn a_goal_is_only_set_by_a_message_s_first_word() {
        assert_eq!(names(" $goal the tests pass, then $review"), ["goal", "review"]);
        assert_eq!(names("reach the $goal with $review"), ["review"]);
        let opens = ["$goal", "/goal all green", " \n$goal x"];
        assert!(opens.iter().all(|text| opens_with_goal(text)));
        let not = ["$goals", "/goal-post", "set /goal x", "goal", ""];
        assert!(!not.iter().any(|text| opens_with_goal(text)));
    }

    fn members() -> Vec<(String, String)> {
        [("s", "Scout"), ("l", "Ledger"), ("p", "Painter")].map(|(id, name)| (id.to_string(), name.to_string())).into()
    }

    fn has(bot_id: &str, skill: &str) -> bool {
        matches!((bot_id, skill), ("s", "review" | "deploy") | ("l", "review" | "audit") | ("p", "draw"))
    }

    #[test]
    fn a_skill_goes_to_the_members_that_have_it_and_a_mention_to_those_it_names() {
        let members = members();
        let answering = |text| answering(text, &members, has);
        assert_eq!(answering("how are you"), Answering::Everyone);
        assert_eq!(answering("$review this"), Answering::Skilled(vec!["s", "l"]));
        assert_eq!(answering("$draw a cat"), Answering::Skilled(vec!["p"]));
        assert_eq!(answering("$review then $deploy"), Answering::Skilled(vec!["s"]), "only those with both");
        assert_eq!(answering("$deploy then $draw"), Answering::Unmet(vec!["deploy".into(), "draw".into()]));
        assert_eq!(answering("@Painter $review"), Answering::Mentioned(vec!["p"]), "a mention wins");
        assert_eq!(answering("$nobody-has-this"), Answering::Everyone);
    }

    #[test]
    fn a_message_no_member_can_take_says_which_skills() {
        let skills = |names: &[&str]| names.iter().map(|name| name.to_string()).collect::<Vec<_>>();
        assert_eq!(unmet_text(&skills(&["a", "b"])), "No bot here has both $a and $b");
        assert_eq!(unmet_text(&skills(&["a", "b", "c"])), "No bot here has all of $a, $b and $c");
    }

    #[test]
    fn a_name_may_start_with_a_digit_but_a_number_is_money() {
        assert_eq!(names("$3dprint drivers side"), ["3dprint"]);
        assert_eq!(names("$1e6, $2E10 and $20"), Vec::<&str>::new());
    }
}
