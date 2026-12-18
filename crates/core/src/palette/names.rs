//! How a name fits what is typed in the command panel: a thread's title, a command, a branch. Its
//! words in any order, whatever their case and accents, graded by how each sits: the whole name,
//! a whole word, the start of one, words written together ("vscode" in "VS Code"), inside a word,
//! or with one letter wrong. A search in quotes wants its words as written, whole and together.

use std::ops::Range;

use motile_protocol::search::{ends_word_at, fold, fold_char, position, starts_word_at};

const WHOLE_WORD: f64 = 1.0;
const PREFIX: f64 = 0.7;
/// Added to `PREFIX` by how much of the word was typed.
const PREFIX_LENGTH: f64 = 0.2;
const JOINED: f64 = 0.6;
const TYPO: f64 = 0.45;
const MID_WORD: f64 = 0.3;
/// A word shorter than this is only found where a word starts.
const MID_WORD_MIN: usize = 4;
/// A word shorter than this gets no typo.
const TYPO_MIN: usize = 3;
/// Swapped letters are a typo only in words this short or shorter.
const SWAP_MAX: usize = 4;
const WHOLE_QUERY_BONUS: f64 = 0.5;
const PHRASE_BONUS: f64 = 0.25;
/// What a match through keywords alone grades at most.
const KEYWORDS_ONLY: f64 = 0.65;
/// The words a search may leave unmatched when it has others.
const FILLERS: [&str; 10] = ["a", "an", "and", "for", "in", "of", "on", "the", "to", "with"];
const QUOTES: &[char] = &['"', '“', '”'];

/// What was typed, prepared to grade many names.
#[derive(Clone, Debug)]
pub struct Query {
    words: Vec<Vec<char>>,
    /// The whole search on one line, folded.
    whole: Vec<char>,
    /// Typed in quotes: its words as written, together.
    exact: bool,
}

impl Query {
    pub fn new(text: &str) -> Option<Query> {
        let trimmed = text.trim();
        let exact = trimmed.chars().count() > 1 && trimmed.starts_with(QUOTES) && trimmed.ends_with(QUOTES);
        let unquoted = trimmed.trim_matches(QUOTES);
        let words: Vec<Vec<char>> = unquoted.split_whitespace().map(fold).collect();
        if words.is_empty() {
            return None;
        }
        let whole = fold(&unquoted.split_whitespace().collect::<Vec<_>>().join(" "));
        Some(Query { words, whole, exact })
    }

    /// Fewer than four letters: keywords only count as whole words.
    fn short(&self) -> bool {
        self.whole.len() < MID_WORD_MIN
    }
}

/// A text a name is searched by: its title, or something that says more of it.
#[derive(Clone, Copy, Debug)]
pub struct Field<'a> {
    pub text: &'a str,
    pub weight: f64,
    /// Words may be found inside its words.
    pub mid_word: bool,
    /// A word of the command's that isn't shown: found only where its words start, never with a
    /// typo.
    pub keyword: bool,
}

impl<'a> Field<'a> {
    pub fn title(text: &'a str) -> Self {
        Field { text, weight: 1.0, mid_word: true, keyword: false }
    }

    pub fn other(text: &'a str, weight: f64) -> Self {
        Field { text, weight, mid_word: false, keyword: false }
    }

    pub fn keyword(text: &'a str) -> Self {
        Field { text, weight: 0.6, mid_word: false, keyword: true }
    }
}

/// How well a name fits, and where in each of its fields, in bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Fit {
    pub quality: f64,
    /// The first field is the whole search.
    pub whole_name: bool,
    pub ranges: Vec<Vec<Range<usize>>>,
}

impl Fit {
    /// 3 for the whole name, 2 for a good fit, 1 for a fair one, 0 for a loose one.
    pub fn class(&self) -> u8 {
        match self.quality {
            _ if self.whole_name => 3,
            quality if quality >= 0.7 => 2,
            quality if quality >= 0.4 => 1,
            _ => 0,
        }
    }
}

struct Prepared {
    chars: Vec<char>,
    folded: Vec<char>,
    bytes: Vec<usize>,
}

impl Prepared {
    fn new(text: &str) -> Self {
        let chars: Vec<char> = text.chars().collect();
        let folded = chars.iter().map(|&character| fold_char(character)).collect();
        let mut bytes = Vec::with_capacity(chars.len() + 1);
        let mut at = 0;
        for character in &chars {
            bytes.push(at);
            at += character.len_utf8();
        }
        bytes.push(at);
        Prepared { chars, folded, bytes }
    }

    fn byte_range(&self, range: &Range<usize>) -> Range<usize> {
        self.bytes[range.start]..self.bytes[range.end]
    }

    /// Where the word that starts at `start` ends.
    fn word_end(&self, start: usize) -> usize {
        (start + 1..=self.chars.len()).find(|&end| ends_word_at(&self.chars, end)).unwrap_or(self.chars.len())
    }

    fn word_starts(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.chars.len()).filter(|&at| self.chars[at].is_alphanumeric() && starts_word_at(&self.chars, at))
    }
}

/// How well the fields fit the query, `typos` letting a word have one letter wrong. Nothing when a
/// word that isn't a filler is in none of them.
pub fn fit(query: &Query, fields: &[Field], typos: bool) -> Option<Fit> {
    let prepared: Vec<Prepared> = fields.iter().map(|field| Prepared::new(field.text)).collect();
    let mut ranges: Vec<Vec<Range<usize>>> = vec![Vec::new(); fields.len()];
    let whole_name = prepared.first().is_some_and(|title| title.folded == query.whole);
    if query.exact {
        let (index, range) = prepared.iter().enumerate().find_map(|(index, field)| {
            let keyword = fields[index].keyword;
            whole_words_at(field, &query.whole, 0).filter(|_| !keyword).map(|range| (index, range))
        })?;
        ranges[index].push(prepared[index].byte_range(&range));
        let quality = fields[index].weight * WHOLE_WORD + if whole_name { WHOLE_QUERY_BONUS } else { 0.0 };
        return Some(Fit { quality, whole_name, ranges });
    }
    let fillers_optional = query.words.iter().any(|word| !is_filler(word));
    let (mut total, mut counted, mut only_keywords) = (0.0, 0, true);
    for word in &query.words {
        let best = fields
            .iter()
            .zip(&prepared)
            .enumerate()
            .filter_map(|(index, (field, prepared))| {
                let (score, range) = place(word, field, prepared, query.short(), typos)?;
                Some((score * field.weight, index, range))
            })
            .max_by(|a, b| a.0.total_cmp(&b.0));
        let Some((score, index, range)) = best else {
            if fillers_optional && is_filler(word) {
                continue;
            }
            return None;
        };
        only_keywords &= fields[index].keyword;
        ranges[index].push(prepared[index].byte_range(&range));
        total += score;
        counted += 1;
    }
    if counted == 0 {
        return None;
    }
    let mut quality = total / counted as f64;
    if only_keywords {
        quality = quality.min(KEYWORDS_ONLY);
    }
    if whole_name {
        quality += WHOLE_QUERY_BONUS;
    } else if query.words.len() > 1
        && prepared.first().is_some_and(|title| whole_words_at(title, &query.whole, 0).is_some())
    {
        quality += PHRASE_BONUS;
    }
    for field in &mut ranges {
        field.sort_by_key(|range| range.start);
        field.dedup();
    }
    Some(Fit { quality, whole_name, ranges })
}

fn is_filler(word: &[char]) -> bool {
    FILLERS.iter().any(|filler| filler.chars().eq(word.iter().copied()))
}

/// Where `phrase` first sits in the field as whole words, from `from` on.
fn whole_words_at(field: &Prepared, phrase: &[char], from: usize) -> Option<Range<usize>> {
    let mut from = from;
    while let Some(index) = position(&field.folded, phrase, from) {
        let end = index + phrase.len();
        if starts_word_at(&field.chars, index) && ends_word_at(&field.chars, end) {
            return Some(index..end);
        }
        from = index + 1;
    }
    None
}

/// The best place of one word of the search in a field, and its score there.
fn place(word: &[char], field: &Field, prepared: &Prepared, short: bool, typos: bool) -> Option<(f64, Range<usize>)> {
    let mut best: Option<(f64, Range<usize>)> = None;
    let keep = |best: &mut Option<(f64, Range<usize>)>, score: f64, range: Range<usize>| {
        if best.as_ref().is_none_or(|(kept, _)| score > *kept) {
            *best = Some((score, range));
        }
    };
    let mut from = 0;
    while let Some(index) = position(&prepared.folded, word, from) {
        from = index + 1;
        let end = index + word.len();
        if !starts_word_at(&prepared.chars, index) {
            if field.mid_word && word.len() >= MID_WORD_MIN {
                keep(&mut best, MID_WORD, index..end);
            }
            continue;
        }
        if ends_word_at(&prepared.chars, end) {
            keep(&mut best, WHOLE_WORD, index..end);
        } else if !(field.keyword && short) {
            let length = prepared.word_end(index) - index;
            keep(&mut best, PREFIX + PREFIX_LENGTH * word.len() as f64 / length.max(1) as f64, index..end);
        }
    }
    if field.keyword {
        return best;
    }
    if best.as_ref().is_none_or(|(score, _)| *score < JOINED)
        && let Some(range) = joined(word, prepared)
    {
        keep(&mut best, JOINED, range);
    }
    if typos
        && best.is_none()
        && let Some(range) = typo(word, prepared)
    {
        keep(&mut best, TYPO, range);
    }
    best
}

/// Words of the field written together in the search: "vscode" for "VS Code", "nextjs" for
/// "next.js".
fn joined(word: &[char], field: &Prepared) -> Option<Range<usize>> {
    field.word_starts().find_map(|start| {
        let (mut at, mut matched, mut crossed) = (start, 0, false);
        while matched < word.len() && at < field.chars.len() {
            if !field.chars[at].is_alphanumeric() {
                crossed |= matched > 0;
                at += 1;
                continue;
            }
            if field.folded[at] != word[matched] {
                return None;
            }
            matched += 1;
            at += 1;
        }
        (matched == word.len() && crossed && ends_word_at(&field.chars, at)).then_some(start..at)
    })
}

/// A word of the field, or the start of one, one edit away from `word`: a letter changed, added,
/// left out, or two side by side swapped in a short word. The first letter must be right but for
/// a swap.
fn typo(word: &[char], field: &Prepared) -> Option<Range<usize>> {
    let letters = word.iter().any(|character| character.is_alphabetic());
    if word.len() < TYPO_MIN || !letters {
        return None;
    }
    field.word_starts().find_map(|start| {
        let end = field.word_end(start);
        let whole = &field.folded[start..end];
        let prefix = &field.folded[start..end.min(start + word.len())];
        let close = [whole, prefix].into_iter().any(|candidate| one_edit(word, candidate));
        close.then_some(start..if one_edit(word, whole) { end } else { start + prefix.len() })
    })
}

fn one_edit(word: &[char], candidate: &[char]) -> bool {
    if word == candidate || candidate.is_empty() {
        return false;
    }
    let swapped = word.len() == candidate.len()
        && word.len() <= SWAP_MAX
        && (0..word.len() - 1).any(|at| {
            word[at] == candidate[at + 1]
                && word[at + 1] == candidate[at]
                && word[..at] == candidate[..at]
                && word[at + 2..] == candidate[at + 2..]
        });
    if swapped {
        return true;
    }
    if word[0] != candidate[0] {
        return false;
    }
    match word.len() as isize - candidate.len() as isize {
        0 => word.iter().zip(candidate).filter(|(a, b)| a != b).count() == 1,
        1 => skips_one(word, candidate),
        -1 => skips_one(candidate, word),
        _ => false,
    }
}

/// Whether `longer` is `shorter` with one letter added.
fn skips_one(longer: &[char], shorter: &[char]) -> bool {
    let first_difference = longer.iter().zip(shorter).position(|(a, b)| a != b).unwrap_or(shorter.len());
    longer[first_difference + 1..] == shorter[first_difference..]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn grade(query: &str, title: &str) -> Option<f64> {
        fit(&Query::new(query).unwrap(), &[Field::title(title)], true).map(|fit| fit.quality)
    }

    fn quality(query: &str, title: &str) -> f64 {
        grade(query, title).unwrap_or_else(|| panic!("{query} doesn't fit {title}"))
    }

    #[test]
    fn a_whole_name_beats_a_whole_word_beats_a_start_beats_the_inside() {
        let whole = quality("deploy", "Deploy");
        let word = quality("deploy", "Fix the deploy");
        let start = quality("dep", "Fix the deploy");
        let inside = quality("ploy", "Fix the deploy");
        assert!(whole > word && word > start && start > inside, "{whole} {word} {start} {inside}");
        assert!(grade("plo", "Fix the deploy").is_none());
    }

    #[test]
    fn case_accents_and_word_order_dont_matter() {
        assert_eq!(quality("CAFE ouvert", "Le café est ouvert"), quality("ouvert café", "Le Café est ouvert"));
        assert!(grade("cafe closed", "Le café est ouvert").is_none());
    }

    #[test]
    fn words_start_at_camel_case_digits_and_punctuation() {
        assert_eq!(quality("view", "TranscriptView"), WHOLE_WORD);
        assert_eq!(quality("v2", "api v2"), WHOLE_WORD);
        assert_eq!(quality("rs", "main.rs"), WHOLE_WORD);
    }

    #[test]
    fn words_written_together_and_one_wrong_letter_still_fit() {
        assert_eq!(quality("vscode", "Open in VS Code"), JOINED);
        assert_eq!(quality("deplou", "Fix the deploy"), TYPO);
        assert_eq!(quality("deeploy", "Fix the deploy"), TYPO);
        assert_eq!(quality("tset", "Run the test"), TYPO);
        assert!(grade("deplyo", "Fix the deploy").is_none());
        assert!(grade("xeploy", "Fix the deploy").is_none());
        assert!(fit(&Query::new("deplou").unwrap(), &[Field::title("Fix the deploy")], false).is_none());
        assert!(grade("1234", "Issue 1235").is_none());
    }

    #[test]
    fn fillers_may_be_left_out() {
        assert!(grade("fix of deploy", "Fix deploy").is_some());
        assert!(grade("the", "Fix deploy").is_none());
    }

    #[test]
    fn quotes_want_the_words_whole_and_together() {
        assert!(grade("\"open cafe\"", "Open Café today").is_some());
        assert!(grade("\"open cafe\"", "Open Cafeteria").is_none());
        assert!(grade("\"cafe open\"", "Open Café").is_none());
    }

    #[test]
    fn keywords_only_count_where_their_words_start_and_cap_the_fit() {
        let query = Query::new("theme").unwrap();
        let fit = fit(&query, &[Field::title("Appearance"), Field::keyword("theme dark light")], true).unwrap();
        assert_eq!(fit.quality, KEYWORDS_ONLY.min(0.6));
        assert!(
            super::fit(&Query::new("heme").unwrap(), &[Field::title("Appearance"), Field::keyword("theme")], true)
                .is_none()
        );
    }

    #[test]
    fn the_whole_search_as_a_phrase_lifts_a_title_and_marks_where_it_matched() {
        assert!(quality("fix deploy", "Fix deploy script") > quality("fix deploy", "Deploy and fix script"));
        let fit = fit(&Query::new("café dep").unwrap(), &[Field::title("Le Café deploy")], true).unwrap();
        assert_eq!(fit.ranges[0], vec![3..8, 9..12]);
        assert_eq!(fit.class(), 2);
    }
}
