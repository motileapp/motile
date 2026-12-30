//! What the user asks in the command panel, "Ask AI": a server's writer reads the question once and says
//! which rows of the panel answer it and what to look for in the threads, and every server then looks.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::search::{fold, is_cjk};
use crate::wire::Speaker;

pub const MAX_QUESTION: usize = 1000;
/// How many of the panel's rows go with a question, at most.
pub const MAX_ROWS: usize = 400;
/// What a question may be about, in how many ways each is searched for, and the words of each search.
pub const MAX_IDEAS: usize = 4;
pub const MAX_SEARCHES: usize = 10;
pub const MAX_SEARCH: usize = 60;

/// A question, with what of the client the writer needs to answer it. It has nothing of the threads.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Question {
    pub text: String,
    /// The day it is for the user, as "Wednesday, 2026-12-30".
    pub today: String,
    /// The commands, the settings and the like that the panel offers.
    #[serde(default)]
    pub rows: Vec<AskRow>,
    /// The projects, bots and group chats, and the servers, by the names the user knows them by.
    #[serde(default)]
    pub projects: Vec<String>,
    #[serde(default)]
    pub servers: Vec<String>,
    /// Whether a thread is open, which the user may mean by "here".
    #[serde(default)]
    pub in_thread: bool,
    /// The question this one follows and what was looked for then.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<Box<Asked>>,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Asked {
    pub text: String,
    pub plan: Plan,
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct AskRow {
    pub id: String,
    pub title: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub detail: String,
}

/// What the writer made of a question.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Plan {
    /// The panel's rows that answer it, best first, by id.
    #[serde(default)]
    pub rows: Vec<String>,
    #[serde(default)]
    pub look_in: LookIn,
    /// What it is about, each a few searches that would find it.
    #[serde(default)]
    pub ideas: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_by: Option<Speaker>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlighted_by: Option<Speaker>,
    /// The first and the last day it was, as "2026-12-30".
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from_day: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_day: Option<String>,
    #[serde(default)]
    pub projects: Vec<String>,
    #[serde(default)]
    pub servers: Vec<String>,
    /// Only in the thread that is open.
    #[serde(default)]
    pub this_thread: bool,
    #[serde(default)]
    pub order: Order,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum LookIn {
    /// Nowhere: the question is about the app itself.
    #[default]
    App,
    Threads,
    /// The messages, each as a whole.
    Messages,
    /// The words of a message that say it.
    Quotes,
    Highlights,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug, Default)]
#[serde(rename_all = "snake_case")]
pub enum Order {
    #[default]
    Best,
    Newest,
    Oldest,
}

/// What a server looks for among its threads.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug, Default)]
pub struct Lookup {
    pub look_in: LookIn,
    pub ideas: Vec<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub said_by: Option<Speaker>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlighted_by: Option<Speaker>,
    /// In seconds since 1970, `until` left out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub until: Option<f64>,
    /// Only in these projects, by id, unless there are none.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub projects: Vec<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thread_id: Option<String>,
    #[serde(default)]
    pub order: Order,
}

/// A thread, a message or a highlight a server found.
#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct Sighting {
    pub thread_id: String,
    /// The server the thread is a copy of, when it is one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub origin: Option<String>,
    /// The thread's title, which a client may not know.
    pub title: String,
    /// The message to open it at. Empty when only its title has what was looked for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub item_id: String,
    pub speaker: Speaker,
    /// A few lines around what was found, or what the thread was asked first when only its title has it.
    pub excerpt: String,
    /// The words of the message to light: a highlight's, or the line with what was looked for.
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub words: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub highlighted_by: Option<Speaker>,
    pub at: f64,
    /// How many of the ideas it has, and how well it does among those that have as many.
    pub ideas: u32,
    pub score: f64,
}

/// The first `limit` of what was found, each message once: those with the most ideas, then as asked. In
/// the order of time, those with fewer ideas are left out.
pub fn best(mut found: Vec<Sighting>, order: Order, limit: usize) -> Vec<Sighting> {
    let most = found.iter().map(|sighting| sighting.ideas).max().unwrap_or(0);
    if order != Order::Best {
        found.retain(|sighting| sighting.ideas == most);
    }
    found.sort_by(|a, b| {
        let as_asked = match order {
            Order::Best => b.ideas.cmp(&a.ideas).then(b.score.total_cmp(&a.score)),
            Order::Newest => b.at.total_cmp(&a.at),
            Order::Oldest => a.at.total_cmp(&b.at),
        };
        as_asked.then(b.at.total_cmp(&a.at)).then(a.thread_id.cmp(&b.thread_id))
    });
    // A thread that moved to another server, and a copy, have the messages of the one they are of.
    let mut seen = HashSet::new();
    found.retain(|sighting| {
        let named = if sighting.item_id.is_empty() { &sighting.thread_id } else { &sighting.item_id };
        seen.insert((named.clone(), sighting.words.clone()))
    });
    found.truncate(limit);
    found
}

/// The words of `text` too short for the servers' index of its letters, as "3d" or "ci", each once. Chinese
/// and Japanese have no spaces, so there it is every character and every two of them.
pub fn short_words(text: &str) -> Vec<String> {
    let letters = fold(text);
    let mut words: Vec<String> = Vec::new();
    for run in letters.split(|letter| !letter.is_alphanumeric()).filter(|run| !run.is_empty()) {
        if run.len() < crate::search::TOKEN_MIN {
            words.push(run.iter().collect());
        }
        for (at, _) in run.iter().enumerate().filter(|(_, letter)| is_cjk(**letter)) {
            words.push(run[at].to_string());
            words
                .extend(run.get(at..at + 2).filter(|pair| is_cjk(pair[1])).map(|pair| pair.iter().collect::<String>()));
        }
    }
    words.sort_unstable();
    words.dedup();
    words
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_has_the_most_ideas_comes_first_and_a_message_only_once() {
        let sighting = |thread: &str, item: &str, ideas: u32, score: f64, at: f64| Sighting {
            thread_id: thread.into(),
            origin: None,
            title: String::new(),
            item_id: item.into(),
            speaker: Speaker::User,
            excerpt: String::new(),
            words: String::new(),
            highlighted_by: None,
            at,
            ideas,
            score,
        };
        let found = vec![
            sighting("one", "a", 1, 9.0, 4.0),
            sighting("both", "b", 2, 1.0, 1.0),
            sighting("moved", "b", 2, 2.0, 2.0),
            sighting("later", "c", 2, 0.5, 3.0),
        ];
        let threads =
            |order| best(found.clone(), order, 3).into_iter().map(|sighting| sighting.thread_id).collect::<Vec<_>>();
        assert_eq!(threads(Order::Best), ["moved", "later", "one"]);
        assert_eq!(threads(Order::Newest), ["later", "moved"]);
        assert_eq!(threads(Order::Oldest), ["both", "later"]);
    }

    #[test]
    fn the_short_words_of_a_message_are_whole_words_whatever_their_case() {
        assert_eq!(short_words("Create a 3D scene, a CI job for C# (3d)."), ["3d", "a", "c", "ci"]);
        assert_eq!(short_words("the model is 1080p"), ["is"]);
        assert_eq!(short_words("模型 ok"), ["ok", "型", "模", "模型"]);
        assert!(short_words("router").is_empty());
    }
}
