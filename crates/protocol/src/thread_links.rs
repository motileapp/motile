//! How a message names a thread: a Markdown link to `motile://thread/<server>/<thread>`, written by
//! the user or an agent. The clients draw it as a chip that opens the thread, and the server tells
//! the agent to read it. A link without its server names a thread of the message's own.

use std::ops::Range;

pub const SCHEME: &str = "motile://thread/";

/// A thread a message names, where its link is in bytes, and the thread's title as written.
#[derive(Clone, PartialEq, Debug)]
pub struct ThreadLink<'a> {
    pub range: Range<usize>,
    pub title: &'a str,
    pub server: Option<&'a str>,
    pub thread_id: &'a str,
}

/// The address of a thread of `server`, or of the message's own server.
pub fn url(server: Option<&str>, thread_id: &str) -> String {
    match server {
        Some(server) => format!("{SCHEME}{server}/{thread_id}"),
        None => format!("{SCHEME}{thread_id}"),
    }
}

/// The link to a thread, as it is written in a message.
pub fn link(server: Option<&str>, thread_id: &str, title: &str) -> String {
    format!("[{}]({})", label(title), url(server, thread_id))
}

/// A title as a link's text: on one line, without the brackets that would end it.
pub fn label(title: &str) -> String {
    let flat: String =
        title.chars().map(|c| if matches!(c, '[' | ']' | '\\') || c.is_control() { ' ' } else { c }).collect();
    let words: Vec<&str> = flat.split_whitespace().collect();
    if words.is_empty() { "Thread".to_string() } else { words.join(" ") }
}

/// The server and the thread an address names: `motile://thread/<server>/<thread>`, or
/// `motile://thread/<thread>` for a thread of the message's own server.
pub fn parse(url: &str) -> Option<(Option<&str>, &str)> {
    let rest = url.strip_prefix(SCHEME)?;
    let segment = |part: &str| {
        !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    match rest.split('/').collect::<Vec<_>>()[..] {
        [thread] if segment(thread) => Some((None, thread)),
        [server, thread] if segment(server) && segment(thread) => Some((Some(server), thread)),
        _ => None,
    }
}

/// Where a bot opens: `motile://bot/<server>/<bot>`.
pub const BOT_SCHEME: &str = "motile://bot/";

pub fn bot_url(server: &str, bot_id: &str) -> String {
    format!("{BOT_SCHEME}{server}/{bot_id}")
}

/// The server and the bot a bot's address names.
pub fn parse_bot(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix(BOT_SCHEME)?;
    let (server, bot) = rest.split_once('/')?;
    let segment = |part: &str| {
        !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (segment(server) && segment(bot)).then_some((server, bot))
}

/// Where a group chat opens: `motile://group/<server>/<group>`.
pub const GROUP_SCHEME: &str = "motile://group/";

pub fn group_url(server: &str, group_id: &str) -> String {
    format!("{GROUP_SCHEME}{server}/{group_id}")
}

/// The server and the group chat a group chat's address names.
pub fn parse_group(url: &str) -> Option<(&str, &str)> {
    let rest = url.strip_prefix(GROUP_SCHEME)?;
    let (server, group) = rest.split_once('/')?;
    let segment = |part: &str| {
        !part.is_empty() && part.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
    };
    (segment(server) && segment(group)).then_some((server, group))
}

/// The thread links written in `text`, in order.
pub fn links(text: &str) -> Vec<ThreadLink<'_>> {
    scheme_links(text, SCHEME)
        .into_iter()
        .filter_map(|(range, title, url)| {
            let (server, thread_id) = parse(url)?;
            Some(ThreadLink { range, title, server, thread_id })
        })
        .collect()
}

/// The Markdown links to `scheme` written in `text`, in order: where each is, its text and its address.
pub fn scheme_links<'a>(text: &'a str, scheme: &str) -> Vec<(Range<usize>, &'a str, &'a str)> {
    let mut found = Vec::new();
    let mut from = 0;
    let opening = format!("]({scheme}");
    while let Some(at) = text[from..].find(&opening) {
        let close = from + at;
        from = close + 2;
        let Some(open) = text[..close].rfind(['[', ']', '\n']).filter(|&open| text[open..].starts_with('[')) else {
            continue;
        };
        let Some(end) = text[close + 2..].find([')', ' ', '\n']).map(|end| close + 2 + end) else { continue };
        if !text[end..].starts_with(')') {
            continue;
        }
        found.push((open..end + 1, &text[open + 1..close], &text[close + 2..end]));
        from = end + 1;
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_bots_address_names_its_server_and_the_bot() {
        let url = bot_url("s1", "b-1");

        assert_eq!(url, "motile://bot/s1/b-1");
        assert_eq!(parse_bot(&url), Some(("s1", "b-1")));
        assert_eq!(parse_bot("motile://bot/b-1"), None);
        assert_eq!(parse_bot("motile://bot/s1/b 1"), None);
        assert_eq!(parse("motile://bot/s1/b-1"), None);
    }

    #[test]
    fn a_group_chats_address_names_its_server_and_the_group() {
        let url = group_url("s1", "g-1");

        assert_eq!(url, "motile://group/s1/g-1");
        assert_eq!(parse_group(&url), Some(("s1", "g-1")));
        assert_eq!(parse_group("motile://group/g-1"), None);
        assert_eq!(parse_bot(&url), None);
        assert_eq!(parse(&url), None);
    }

    #[test]
    fn a_link_names_a_thread_of_a_server_or_of_the_message_s_own() {
        let text = "see [Fix the clamp](motile://thread/s1/t-1) and [Notes](motile://thread/t2).";
        let found = links(text);
        assert_eq!(found.len(), 2);
        assert_eq!((found[0].title, found[0].server, found[0].thread_id), ("Fix the clamp", Some("s1"), "t-1"));
        assert_eq!(&text[found[0].range.clone()], "[Fix the clamp](motile://thread/s1/t-1)");
        assert_eq!((found[1].title, found[1].server, found[1].thread_id), ("Notes", None, "t2"));
    }

    #[test]
    fn what_is_not_a_whole_thread_link_is_left_as_written() {
        assert!(links("[a](https://motile.app) [b](motile://thread/) [c](motile://thread/a/b/c)").is_empty());
        assert!(links("[open(motile://thread/t1)").is_empty());
        assert!(links("[a](motile://thread/t1").is_empty());
        assert_eq!(links("[x] [a](motile://thread/t1)")[0].title, "a");
    }

    #[test]
    fn a_title_is_written_on_one_line_without_what_would_end_its_link() {
        assert_eq!(link(Some("s1"), "t1", "Why [clamp]\nnow"), "[Why clamp now](motile://thread/s1/t1)");
        assert_eq!(label("  "), "Thread");
        let written = link(None, "t1", "a]b");
        assert_eq!(links(&written)[0].title, "a b");
    }
}
