//! What becomes of every engine's text before it goes into the draft: the dictionaries' terms in
//! place of what they are misheard as, and the fillers left out.

use motile_protocol::voice::VoiceWord;

/// The most entries the personal and the project's dictionary have together.
pub const MAX_WORDS: usize = 100;

/// The project's entries, then the personal ones it doesn't have, at most `MAX_WORDS`.
pub fn merge(personal: &[VoiceWord], project: &[VoiceWord]) -> Vec<VoiceWord> {
    let mut words: Vec<VoiceWord> = project.to_vec();
    for word in personal {
        if !words.iter().any(|kept| kept.term.to_lowercase() == word.term.to_lowercase()) {
            words.push(word.clone());
        }
    }
    words.retain(|word| !word.term.trim().is_empty());
    words.truncate(MAX_WORDS);
    words
}

/// The terms, for the engines that take words to expect.
pub fn terms(words: &[VoiceWord]) -> Vec<String> {
    words.iter().map(|word| word.term.clone()).collect()
}

/// The terms as Whisper's initial prompt.
pub fn prompt(words: &[VoiceWord]) -> Option<String> {
    Some(terms(words).join(", ")).filter(|prompt| !prompt.is_empty())
}

pub fn polish(text: &str, words: &[VoiceWord], remove_fillers: bool) -> String {
    let text = replace_words(text, words);
    let text = if remove_fillers { without_fillers(&text) } else { text };
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn lower(char: char) -> char {
    char.to_lowercase().next().unwrap_or(char)
}

/// Each alias, and the term written otherwise, as the term, matched whole and in any case.
pub fn replace_words(text: &str, words: &[VoiceWord]) -> String {
    let mut spellings: Vec<(Vec<char>, &str)> = words
        .iter()
        .flat_map(|word| word.aliases.iter().chain([&word.term]).map(move |alias| (alias.trim(), word.term.trim())))
        .filter(|(alias, _)| !alias.is_empty())
        .map(|(alias, term)| (alias.chars().map(lower).collect(), term))
        .collect();
    spellings.sort_by_key(|(alias, _)| std::cmp::Reverse(alias.len()));
    let chars: Vec<char> = text.chars().collect();
    let folded: Vec<char> = chars.iter().copied().map(lower).collect();
    let is_word = |at: usize| chars.get(at).is_some_and(|char| char.is_alphanumeric());
    let mut out = String::with_capacity(text.len());
    let mut at = 0;
    while at < chars.len() {
        let starts = at == 0 || !is_word(at - 1);
        let found =
            spellings.iter().find(|(alias, _)| starts && folded[at..].starts_with(alias) && !is_word(at + alias.len()));
        match found {
            Some((alias, term)) => {
                out.push_str(term);
                at += alias.len();
            }
            None => {
                out.push(chars[at]);
                at += 1;
            }
        }
    }
    out
}

const FILLERS: [&str; 15] =
    ["um", "umm", "uh", "uhh", "uhm", "erm", "hmm", "hm", "mm", "ee", "eee", "eh", "ıı", "ııı", "hıı"];
/// What "şey" follows when it means "thing" rather than standing alone.
const SEY_AFTER: [&str; 11] = ["bir", "bi", "her", "hiçbir", "hiç", "o", "bu", "şu", "başka", "aynı", "ne"];

/// The text without um, uh, erm, hmm and the Turkish ee, ıı and a lone şey, with the commas
/// that went with them.
pub fn without_fillers(text: &str) -> String {
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut kept: Vec<String> = Vec::new();
    let mut capitalize = false;
    for (index, token) in tokens.iter().enumerate() {
        let core = token.trim_end_matches([',', '.', '!', '?', '…', ';', ':']);
        let after = &token[core.len()..];
        let folded = core.to_lowercase();
        let before = kept.last().map(|word| word.trim_end_matches([',', ';', ':']).to_lowercase());
        let lone_sey = folded == "şey"
            && (after.starts_with([',', '…', '.', '!', '?']) || index + 1 == tokens.len())
            && !before.as_deref().is_some_and(|before| SEY_AFTER.contains(&before));
        if !FILLERS.contains(&folded.as_str()) && !lone_sey {
            let mut word = token.to_string();
            if std::mem::take(&mut capitalize) {
                word = capitalized(&word);
            }
            kept.push(word);
            continue;
        }
        let starts_sentence = kept.last().is_none_or(|word| word.ends_with(['.', '!', '?', '…']));
        let ends = after.trim_start_matches(['.', '…']).starts_with(['!', '?']) || after == ".";
        match kept.last_mut() {
            Some(previous) if ends && !previous.ends_with(['.', '!', '?', '…', ',']) => previous.push_str(after),
            Some(previous) if ends => {
                let trimmed = previous.trim_end_matches(',').to_string();
                *previous = trimmed + after;
            }
            _ => {}
        }
        if starts_sentence && core.starts_with(char::is_uppercase) && !ends {
            capitalize = true;
        }
    }
    kept.join(" ")
}

fn capitalized(word: &str) -> String {
    let mut chars = word.chars();
    let Some(first) = chars.next() else { return String::new() };
    first.to_uppercase().chain(chars).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(term: &str, aliases: &[&str]) -> VoiceWord {
        VoiceWord { term: term.into(), aliases: aliases.iter().map(|alias| alias.to_string()).collect() }
    }

    #[test]
    fn aliases_become_their_term_only_as_whole_words() {
        let words = [word("Motile", &["motel", "mo tile"]), word("GitHub", &[])];
        assert_eq!(
            replace_words("Open the Motel app, push to github, then mo tile. Motels stay.", &words),
            "Open the Motile app, push to GitHub, then Motile. Motels stay."
        );
        assert_eq!(replace_words("İstanbul'da MOTEL var", &words), "İstanbul'da Motile var");
    }

    #[test]
    fn the_projects_entries_win_and_the_dictionary_is_capped() {
        let personal = [word("Motile", &["motel"]), word("Ricrac", &["rick rack"])];
        let project = [word("motile", &["mottle"])];
        let merged = merge(&personal, &project);
        assert_eq!(merged, vec![word("motile", &["mottle"]), word("Ricrac", &["rick rack"])]);
        let many: Vec<VoiceWord> = (0..150).map(|n| word(&n.to_string(), &[])).collect();
        assert_eq!(merge(&many, &[]).len(), MAX_WORDS);
        assert_eq!(prompt(&merged).as_deref(), Some("motile, Ricrac"));
    }

    #[test]
    fn fillers_go_with_their_commas() {
        assert_eq!(without_fillers("Um, so we ship it, uh, tomorrow."), "So we ship it, tomorrow.");
        assert_eq!(without_fillers("I think, hmm."), "I think.");
        assert_eq!(without_fillers("Hmm"), "");
        assert_eq!(without_fillers("The umbrella is here"), "The umbrella is here");
    }

    #[test]
    fn turkish_fillers_go_but_a_sey_that_means_thing_stays() {
        assert_eq!(without_fillers("Şey, yarın gelirim."), "Yarın gelirim.");
        assert_eq!(without_fillers("Ee, bir şey söyleyeceğim, ıı, sonra."), "Bir şey söyleyeceğim, sonra.");
        assert_eq!(without_fillers("Aklıma bir şey."), "Aklıma bir şey.");
    }

    #[test]
    fn polishing_replaces_words_then_drops_fillers() {
        let words = [word("Motile", &["motel"])];
        assert_eq!(polish("Uh, open  motel", &words, true), "Open Motile");
        assert_eq!(polish("Uh, open motel", &words, false), "Uh, open Motile");
    }
}
