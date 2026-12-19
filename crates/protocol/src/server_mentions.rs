//! How a message names one of the account's servers: a Markdown link to `motile://server/<key>`,
//! as `[studio](motile://server/3d68…)`. The clients show it as a chip with the server's icon, and
//! the server tells the agent how to work there. A server group is named alike, by its id:
//! `[Minis](motile://server-group/5f1c…)`.

use std::ops::Range;

use crate::thread_links::{self, scheme_links};

pub const SCHEME: &str = "motile://server/";
pub const GROUP_SCHEME: &str = "motile://server-group/";

/// A server or a server group a text names, where its link is in bytes, its name as written, and
/// its key or the group's id.
#[derive(Debug, PartialEq)]
pub struct Mention<'a> {
    pub range: Range<usize>,
    pub name: &'a str,
    pub key: &'a str,
    pub group: bool,
}

/// What a message writes to name the server.
pub fn written(key: &str, name: &str) -> String {
    format!("[{}]({SCHEME}{key})", thread_links::label(name))
}

/// What a message writes to name the server group.
pub fn written_group(id: &str, name: &str) -> String {
    format!("[{}]({GROUP_SCHEME}{id})", thread_links::label(name))
}

/// The servers and the server groups `text` names, in order.
pub fn mentions(text: &str) -> Vec<Mention<'_>> {
    let named = |scheme: &str, group: bool, valid: fn(char) -> bool| {
        scheme_links(text, scheme)
            .into_iter()
            .filter_map(|(range, name, url)| {
                let key = url.strip_prefix(scheme)?;
                (!key.is_empty() && key.chars().all(valid)).then_some(Mention { range, name, key, group })
            })
            .collect::<Vec<_>>()
    };
    let mut found = named(SCHEME, false, |c| c.is_ascii_alphanumeric());
    found.extend(named(GROUP_SCHEME, true, |c| c.is_ascii_alphanumeric() || c == '-'));
    found.sort_by_key(|mention| mention.range.start);
    found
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
    fn a_group_s_mention_names_it_by_its_id_among_the_servers() {
        let text = "Run it on [Minis](motile://server-group/5f1c-77ab) or [studio](motile://server/ab12).";
        let found: Vec<(&str, &str, bool)> =
            mentions(text).into_iter().map(|mention| (mention.name, mention.key, mention.group)).collect();
        assert_eq!(found, [("Minis", "5f1c-77ab", true), ("studio", "ab12", false)]);
        assert_eq!(written_group("5f1c", "Mac [minis]"), "[Mac minis](motile://server-group/5f1c)");
    }

    #[test]
    fn what_only_looks_like_a_mention_is_none() {
        assert!(mentions("[a](motile://server/) [b](motile://server/a/b) [c](motile://thread/t1)").is_empty());
        assert!(
            mentions("[a](motile://server-group/) [b](motile://server-group/a/b) [c](motile://server/a-b)").is_empty()
        );
        assert!(mentions("[a](motile://server/ab12").is_empty());
    }

    #[test]
    fn a_server_s_mention_is_written_on_one_line() {
        assert_eq!(written("ab12", "Yekta's [Mac]\nmini"), "[Yekta's Mac mini](motile://server/ab12)");
        assert_eq!(mentions(&written("ab12", "a]b"))[0].name, "a b");
    }
}
