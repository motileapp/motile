//! How a message names a bot: a Markdown link to `motile://bot/<server>/<bot>`, as
//! `[Scout](motile://bot/3d68…/b1)`. The clients show it as a chip with the bot's face, and the
//! server tells the agent how to read the bot's chat and ask it. Naming a bot asks it nothing.

use std::ops::Range;

use crate::thread_links::{self, BOT_SCHEME, parse_bot, scheme_links};

/// A bot a text names, where its link is in bytes, and its name as written.
#[derive(Debug, PartialEq)]
pub struct Mention<'a> {
    pub range: Range<usize>,
    pub name: &'a str,
    pub server: &'a str,
    pub bot_id: &'a str,
}

/// What a message writes to name the bot.
pub fn written(server: &str, bot_id: &str, name: &str) -> String {
    format!("[{}]({})", thread_links::label(name), thread_links::bot_url(server, bot_id))
}

/// The bots `text` names, in order.
pub fn mentions(text: &str) -> Vec<Mention<'_>> {
    scheme_links(text, BOT_SCHEME)
        .into_iter()
        .filter_map(|(range, name, url)| {
            let (server, bot_id) = parse_bot(url)?;
            Some(Mention { range, name, server, bot_id })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_mention_names_the_bot_by_its_server_and_id() {
        let text = "Check what [Scout](motile://bot/ab12/b-1) does, and [Ledger](motile://bot/cd34/b2).";
        let found: Vec<(&str, &str, &str, &str)> = mentions(text)
            .into_iter()
            .map(|mention| (&text[mention.range], mention.name, mention.server, mention.bot_id))
            .collect();
        assert_eq!(
            found,
            [
                ("[Scout](motile://bot/ab12/b-1)", "Scout", "ab12", "b-1"),
                ("[Ledger](motile://bot/cd34/b2)", "Ledger", "cd34", "b2"),
            ]
        );
    }

    #[test]
    fn what_only_looks_like_a_mention_is_none() {
        assert!(mentions("[a](motile://bot/b1) [b](motile://bot/s/b 1) [c](motile://thread/s/t1)").is_empty());
    }

    #[test]
    fn a_bot_s_mention_is_written_on_one_line() {
        assert_eq!(written("ab12", "b1", "Scout [the]\nbot"), "[Scout the bot](motile://bot/ab12/b1)");
    }
}
