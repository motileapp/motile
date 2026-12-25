//! The tool lists agents are reading a page at a time, each kept until its last page makes it whole.

use std::sync::{Mutex, MutexGuard};

use motile_protocol::gateway_wire::McpTool;

/// How many unfinished lists are kept; the one begun first goes first.
const MAX_LISTINGS: usize = 64;

/// One agent's session with one MCP server, the only one whose pages are put together.
#[derive(Clone, Debug, PartialEq)]
pub struct Reader {
    pub server: String,
    pub thread: String,
    pub mcp_server: String,
    /// `None` when the MCP server gives no sessions.
    pub session: Option<String>,
}

struct Page {
    tools: Vec<McpTool>,
    next: Option<String>,
}

struct Listing {
    reader: Reader,
    pages: Vec<Page>,
}

/// In the order they were begun.
#[derive(Default)]
pub struct Listings(Mutex<Vec<Listing>>);

impl Listings {
    /// Takes the page `reader` was given for `cursor`. Gives every tool once the list is whole: read
    /// from its first page to its last, each with the cursor the page before it gave.
    pub fn read(
        &self,
        reader: Reader,
        cursor: Option<&str>,
        tools: Vec<McpTool>,
        next: Option<&str>,
    ) -> Option<Vec<McpTool>> {
        let mut listings = self.lock();
        let index = match cursor {
            None => {
                listings.retain(|listing| listing.reader != reader);
                listings.push(Listing { reader: reader.clone(), pages: vec![] });
                listings.len() - 1
            }
            Some(cursor) => {
                let index = listings.iter().position(|listing| listing.reader == reader)?;
                let pages = &mut listings[index].pages;
                let before = pages.iter().position(|page| page.next.as_deref() == Some(cursor))?;
                pages.truncate(before + 1);
                index
            }
        };
        let pages = &mut listings[index].pages;
        let goes_round = next.is_some() && pages.iter().any(|page| page.next.as_deref() == next);
        if goes_round {
            listings.remove(index);
            return None;
        }
        pages.push(Page { tools, next: next.map(String::from) });
        if next.is_some() {
            if listings.len() > MAX_LISTINGS {
                listings.remove(0);
            }
            return None;
        }
        let whole = listings[index].pages.drain(..).flat_map(|page| page.tools).collect();
        let begun_later = listings.split_off(index + 1);
        listings.retain(|listing| listing.reader.mcp_server != reader.mcp_server);
        listings.extend(begun_later);
        Some(whole)
    }

    /// Drops the unfinished lists of an MCP server whose whole list was just read.
    pub fn forget(&self, mcp_server: &str) {
        self.lock().retain(|listing| listing.reader.mcp_server != mcp_server);
    }

    fn lock(&self) -> MutexGuard<'_, Vec<Listing>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mcp::tool_of;
    use serde_json::json;

    fn reader(session: &str) -> Reader {
        Reader { server: "s".into(), thread: "t".into(), mcp_server: "m".into(), session: Some(session.into()) }
    }

    /// Reads a page of one tool, and gives the names of the whole list once it is.
    fn read(
        listings: &Listings,
        session: &str,
        cursor: Option<&str>,
        tool: &str,
        next: Option<&str>,
    ) -> Option<Vec<String>> {
        let tools = vec![tool_of(&json!({"name": tool})).unwrap()];
        let whole = listings.read(reader(session), cursor, tools, next)?;
        Some(whole.into_iter().map(|tool| tool.name).collect())
    }

    #[test]
    fn a_page_asked_for_again_counts_once() {
        let listings = Listings::default();
        read(&listings, "a", None, "one", Some("2"));
        read(&listings, "a", Some("2"), "two", Some("3"));
        read(&listings, "a", Some("2"), "two again", Some("3"));
        assert_eq!(read(&listings, "a", Some("3"), "three", None).unwrap(), ["one", "two again", "three"]);
        assert_eq!(read(&listings, "a", Some("3"), "three", None), None, "the list was already whole");
    }

    #[test]
    fn a_list_begun_again_leaves_the_first_try_behind() {
        let listings = Listings::default();
        read(&listings, "a", None, "one", Some("old"));
        read(&listings, "a", None, "one", Some("new"));
        assert_eq!(read(&listings, "a", Some("old"), "two", None), None);
        assert_eq!(read(&listings, "a", Some("new"), "two", None).unwrap(), ["one", "two"]);
    }

    #[test]
    fn a_list_whose_cursors_go_round_is_never_whole() {
        let listings = Listings::default();
        read(&listings, "a", None, "one", Some("same"));
        read(&listings, "a", Some("same"), "two", Some("same"));
        assert_eq!(read(&listings, "a", Some("same"), "three", None), None);
    }

    #[test]
    fn a_whole_list_ends_those_begun_before_it() {
        let listings = Listings::default();
        for session in ["older", "whole", "newer"] {
            read(&listings, session, None, session, Some("2"));
        }
        assert_eq!(read(&listings, "whole", Some("2"), "two", None).unwrap(), ["whole", "two"]);
        assert_eq!(read(&listings, "older", Some("2"), "two", None), None);
        assert_eq!(read(&listings, "newer", Some("2"), "two", None).unwrap(), ["newer", "two"]);
    }

    #[test]
    fn unfinished_lists_dont_pile_up() {
        let listings = Listings::default();
        for session in 0..=MAX_LISTINGS {
            read(&listings, &session.to_string(), None, "one", Some("2"));
        }
        assert_eq!(read(&listings, "0", Some("2"), "two", None), None);
        assert_eq!(read(&listings, "1", Some("2"), "two", None).unwrap(), ["one", "two"]);
    }
}
