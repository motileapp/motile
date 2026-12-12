//! How a message names one of the account's servers: a Markdown link to `motile://server/<key>`,
//! as `[studio](motile://server/3d68…)`. The clients show it as a chip with the server's icon, and
//! the server tells the agent how to work there.

use std::ops::Range;

use crate::thread_links::{self, scheme_links};

pub const SCHEME: &str = "motile://server/";

/// A server a text names, where its link is in bytes, and its name as written.
#[derive(Debug, PartialEq)]
pub struct Mention<'a> {
    pub range: Range<usize>,
    pub name: &'a str,
    pub key: &'a str,
}

/// What a message writes to name the server.
pub fn written(key: &str, name: &str) -> String {
    format!("[{}]({SCHEME}{key})", thread_links::label(name))
}

/// The servers `text` names, in order.
pub fn mentions(text: &str) -> Vec<Mention<'_>> {
    scheme_links(text, SCHEME)
        .into_iter()
        .filter_map(|(range, name, url)| {
            let key = url.strip_prefix(SCHEME)?;
            let valid = !key.is_empty() && key.chars().all(|c| c.is_ascii_alphanumeric());
            valid.then_some(Mention { range, name, key })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mention_names_the_server_by_its_key_and_its_name() {
        let text = "Run it on [studio](motile://server/ab12) and [My Mac](motile://server/cd34).";
        let found: Vec<(&str, &str, &str)> =
            mentions(text).into_iter().map(|mention| (&text[mention.range], mention.name, mention.key)).collect();
        assert_eq!(
            found,
            [
                ("[studio](motile://server/ab12)", "studio", "ab12"),
                ("[My Mac](motile://server/cd34)", "My Mac", "cd34"),
            ]
        );
    }

    #[test]
    fn what_only_looks_like_a_mention_is_none() {
        assert!(mentions("[a](motile://server/) [b](motile://server/a/b) [c](motile://thread/t1)").is_empty());
        assert!(mentions("[a](motile://server/ab12").is_empty());
    }

    #[test]
    fn a_server_s_mention_is_written_on_one_line() {
        assert_eq!(written("ab12", "Yekta's [Mac]\nmini"), "[Yekta's Mac mini](motile://server/ab12)");
        assert_eq!(mentions(&written("ab12", "a]b"))[0].name, "a b");
    }
}
