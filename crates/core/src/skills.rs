//! The skills the composer offers while a word starts with `$` or `/`: those of the composer's
//! agent's account in its project, best match first, and the chips a message's `$name`s become.
//! While a word starts with `@`, the account's other servers, the models of its server and the
//! threads its agent can read, whose mentions and links become chips too.
//! Every client shows the same.

use std::ops::Range;

use motile_protocol::skills::is_name_character;
use motile_protocol::wire::{Skill, SkillMention, SkillSource};
use serde::Serialize;

use crate::model_mentions::{self, KnownModel, MenuModel};
use crate::render::markdown::utf16_len;
use crate::render::rows::{SkillChip, skill_chips};
use crate::server_mentions::{self, KnownServer, MenuServer};
use crate::usage::agent_name;

/// What the composer shows while a skill is typed: the word typed so far, which the chosen
/// skill replaces, and the skills it could be. No rows when nothing fits.
#[derive(Serialize, Debug, PartialEq, Default)]
pub struct Menu {
    pub typed: String,
    pub rows: Vec<MenuRow>,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct MenuRow {
    pub name: String,
    pub label: String,
    pub description: String,
    /// Where it comes from, and the symbol that says so on its chip: Lucide's name, or `motile`
    /// for Motile's mark.
    pub source: &'static str,
    pub source_symbol: &'static str,
    /// The row's own symbol.
    pub symbol: &'static str,
    /// The link to the thread the row is, which choosing it writes in place of what was typed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
    /// The model the row is, whose mention choosing it writes in place of what was typed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub model: Option<MenuModel>,
    /// The server the row is, whose mention choosing it writes in place of what was typed.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub server: Option<MenuServer>,
}

/// The models and the servers a message's chips are named by.
#[derive(Default)]
pub struct Named {
    pub models: Vec<KnownModel>,
    pub servers: Vec<KnownServer>,
}

/// A thread the `@` menu may offer.
pub struct ThreadChoice {
    pub id: String,
    pub title: String,
    /// The link that names it in a message.
    pub link: String,
    /// Its project, and its server when that isn't the composer's.
    pub description: String,
    pub side_chat: bool,
    pub updated_at: f64,
}

/// The most threads the `@` menu lists.
const THREADS_LISTED: usize = 8;
const THREAD_SYMBOL: &str = "message-square";
const MODEL_SYMBOL: &str = "cpu";
const SERVER_SYMBOL: &str = "server";

/// Motile's own commands, which start a side chat of the thread.
const SIDE_CHAT_COMMANDS: [(&str, &str); 2] =
    [("side", "Ask a side question in a side chat"), ("btw", "Ask a side question in a side chat, as /side does")];
const SIDE_CHAT_SYMBOL: &str = "messages-square";

/// The question of a message that starts a side chat, `/side <question>` or `/btw <question>`,
/// `$` in place of `/` too, which may be empty.
pub fn side_question(text: &str) -> Option<&str> {
    side_command(text).map(|(range, _)| text[range.end..].trim())
}

/// The side chat command a message starts with: where it is, and its name.
fn side_command(text: &str) -> Option<(Range<usize>, &'static str)> {
    let start = text.len() - text.trim_start().len();
    let rest = text[start..].strip_prefix(['/', '$'])?;
    let (name, _) = SIDE_CHAT_COMMANDS.iter().find(|(name, _)| {
        rest.strip_prefix(name).is_some_and(|after| after.is_empty() || after.starts_with(char::is_whitespace))
    })?;
    Some((start..start + 1 + name.len(), name))
}

/// The word that ends `before_cursor` when it starts with `$` or `/` and could go on to be a
/// skill's name.
pub fn typed(before_cursor: &str) -> Option<&str> {
    let start = before_cursor.rfind(char::is_whitespace).map_or(0, |at| at + 1);
    let word = &before_cursor[start..];
    let query = word.strip_prefix(['$', '/'])?;
    query.chars().all(is_name_character).then_some(word)
}

/// The menu for `before_cursor`, or `None` when no skill fits what is typed. With `side_chats`,
/// `/side` and `/btw` come first where they fit.
pub fn menu(before_cursor: &str, skills: &[Skill], side_chats: bool) -> Option<Menu> {
    let typed = typed(before_cursor)?;
    let query = typed[1..].to_lowercase();
    // A side chat starts from a message that starts with its command.
    let at_start = before_cursor.trim_start().len() == typed.len();
    let commands = SIDE_CHAT_COMMANDS.iter().filter(|_| side_chats && at_start);
    let commands =
        commands.filter(|(name, _)| query.is_empty() || fit(name, &query).is_some()).map(|(name, about)| MenuRow {
            name: name.to_string(),
            label: name.to_string(),
            description: about.to_string(),
            source: "Motile",
            source_symbol: "motile",
            symbol: SIDE_CHAT_SYMBOL,
            link: None,
            model: None,
            server: None,
        });
    let mut ranked: Vec<(u32, &Skill)> =
        skills.iter().filter_map(|skill| Some((score(skill, &query)?, skill))).collect();
    ranked.sort_by_key(|(score, skill)| (*score, skill.label.to_lowercase()));
    let rows = ranked.into_iter().map(|(_, skill)| MenuRow {
        name: skill.name.clone(),
        label: skill.label.clone(),
        description: skill.description.clone(),
        source: source_label(skill.source),
        source_symbol: source_symbol(skill.source),
        symbol: source_symbol(skill.source),
        link: None,
        model: None,
        server: None,
    });
    let rows: Vec<MenuRow> = commands.chain(rows).collect();
    (!rows.is_empty()).then(|| Menu { typed: typed.to_string(), rows })
}

/// The menu while the word that ends `before_cursor` starts with `@`: the servers and the models
/// whose names fit what follows it, then the threads whose titles do, the open thread's side chats
/// first, then the most recent. `None` when no word starts with `@`.
pub fn mention_menu(
    before_cursor: &str,
    threads: &[ThreadChoice],
    models: &[KnownModel],
    servers: &[KnownServer],
) -> Option<Menu> {
    let start = before_cursor.rfind(char::is_whitespace).map_or(0, |at| at + 1);
    let typed = &before_cursor[start..];
    let query = typed.strip_prefix('@')?.to_lowercase();
    let mut ranked: Vec<(u32, &ThreadChoice)> = threads
        .iter()
        .filter_map(|thread| {
            let score = if query.is_empty() { Some(0) } else { fit(&thread.title.to_lowercase(), &query) };
            Some((score?, thread))
        })
        .collect();
    ranked.sort_by(|(one_score, one), (other_score, other)| {
        (!one.side_chat, one_score)
            .cmp(&(!other.side_chat, other_score))
            .then(other.updated_at.total_cmp(&one.updated_at))
    });
    let rows = ranked.into_iter().take(THREADS_LISTED).map(|(_, thread)| {
        let (source, symbol) = match thread.side_chat {
            true => ("Side chat", SIDE_CHAT_SYMBOL),
            false => ("Thread", THREAD_SYMBOL),
        };
        MenuRow {
            name: thread.id.clone(),
            label: thread.title.clone(),
            description: thread.description.clone(),
            source,
            source_symbol: symbol,
            symbol,
            link: Some(thread.link.clone()),
            model: None,
            server: None,
        }
    });
    let models = model_mentions::fitting(&query, models).into_iter().map(|model| {
        let written = motile_protocol::model_mentions::written(model.agent, &model.id);
        MenuRow {
            name: written.clone(),
            label: model.name.clone(),
            description: agent_name(model.agent).to_string(),
            source: "Model",
            source_symbol: MODEL_SYMBOL,
            symbol: MODEL_SYMBOL,
            link: None,
            model: Some(MenuModel { agent: model.agent, id: model.id.clone(), written }),
            server: None,
        }
    });
    let servers = server_mentions::fitting(&query, servers).into_iter().map(|server| {
        let written = motile_protocol::server_mentions::written(&server.id, &server.name);
        MenuRow {
            name: server.id.clone(),
            label: server.name.clone(),
            description: server.os.clone(),
            source: "Server",
            source_symbol: SERVER_SYMBOL,
            symbol: SERVER_SYMBOL,
            link: None,
            model: None,
            server: Some(MenuServer { id: server.id.clone(), icon: server.icon.clone(), written }),
        }
    });
    Some(Menu { typed: typed.to_string(), rows: servers.chain(models).chain(rows).collect() })
}

/// How well `skill` fits `query`, lower first: its name or label as typed, starting with it, a
/// word of it starting with it, holding it, or holding its letters in order; then its
/// description holding it. Nothing typed lists the project's first, then the user's.
fn score(skill: &Skill, query: &str) -> Option<u32> {
    if query.is_empty() {
        return Some(source_order(skill.source));
    }
    let named = [&skill.name, &skill.label].into_iter().filter_map(|field| fit(&field.to_lowercase(), query)).min();
    let described = || skill.description.to_lowercase().contains(query).then_some(10);
    named.or_else(described)
}

pub(crate) fn fit(field: &str, query: &str) -> Option<u32> {
    let starts_word =
        || field.split(|character: char| !character.is_alphanumeric()).any(|word| word.starts_with(query));
    let in_order = || {
        let mut letters = field.chars();
        query.chars().all(|wanted| letters.any(|character| character == wanted))
    };
    match () {
        _ if field == query => Some(0),
        _ if field.starts_with(query) => Some(1),
        _ if starts_word() => Some(2),
        _ if field.contains(query) => Some(3),
        _ if in_order() => Some(4),
        _ => None,
    }
}

fn source_order(source: SkillSource) -> u32 {
    match source {
        SkillSource::Project => 0,
        SkillSource::Personal => 1,
        SkillSource::Plugin => 2,
        SkillSource::System => 3,
    }
}

fn source_label(source: SkillSource) -> &'static str {
    match source {
        SkillSource::Project => "Project",
        SkillSource::Personal => "Personal",
        SkillSource::Plugin => "Plugin",
        SkillSource::System => "Built in",
    }
}

/// Lucide's name for the symbol.
fn source_symbol(source: SkillSource) -> &'static str {
    match source {
        SkillSource::Project => "folder",
        SkillSource::Personal => "user-round",
        SkillSource::Plugin => "blocks",
        SkillSource::System => "box",
    }
}

/// The `$name`s of `text` that are skills of `skills`, the threads it links to and the models and
/// the servers it names, by their names in `named`, as chips. With `side_chats`, the side chat
/// command the text starts with is one too.
pub fn chips(text: &str, skills: &[Skill], named: &Named, side_chats: bool) -> Vec<SkillChip> {
    let mentions: Vec<SkillMention> =
        skills.iter().map(|skill| SkillMention { name: skill.name.clone(), label: skill.label.clone() }).collect();
    let mut chips = skill_chips(text, &mentions);
    model_mentions::name(&mut chips, &named.models);
    server_mentions::name(&mut chips, &named.servers);
    let Some((range, name)) = side_command(text).filter(|_| side_chats) else { return chips };
    let start = utf16_len(&text[..range.start]);
    chips.retain(|chip| chip.start != start);
    let len = utf16_len(&text[range]);
    chips.insert(
        0,
        SkillChip {
            start,
            len,
            name: name.to_string(),
            label: name.to_string(),
            command: true,
            thread: None,
            file: None,
            quote: None,
            member: None,
            model: None,
            server: None,
        },
    );
    chips
}

#[cfg(test)]
mod tests {
    use super::*;

    fn skill(name: &str, label: &str, description: &str, source: SkillSource) -> Skill {
        Skill { name: name.into(), label: label.into(), description: description.into(), source }
    }

    fn skills() -> Vec<Skill> {
        vec![
            skill("imagegen", "Image Gen", "Generate or edit images", SkillSource::System),
            skill("review", "review", "Review the changes on this branch", SkillSource::Personal),
            skill("ship-it", "ship-it", "Commit, push and open a pull request", SkillSource::Project),
            skill("pdf", "pdf", "Read and fill PDF files", SkillSource::Plugin),
        ]
    }

    fn names(before_cursor: &str) -> Vec<String> {
        menu(before_cursor, &skills(), false)
            .map(|menu| menu.rows.into_iter().map(|row| row.name).collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_word_that_starts_with_a_dollar_or_a_slash_is_a_skill_being_typed() {
        assert_eq!(typed("use $sh"), Some("$sh"));
        assert_eq!(typed("/"), Some("/"));
        assert_eq!(typed("open /Users/me"), None, "a path");
        assert_eq!(typed("use $ship-it "), None, "the word has ended");
        assert_eq!(typed("a$b"), None);
    }

    #[test]
    fn nothing_typed_lists_the_project_s_skills_first_then_the_user_s() {
        assert_eq!(names("$"), ["ship-it", "review", "pdf", "imagegen"]);
    }

    #[test]
    fn the_skills_that_fit_best_come_first() {
        assert_eq!(names("/i"), ["imagegen", "ship-it", "review", "pdf"], "its name starts with it, then a word of it");
        assert_eq!(names("$gen"), ["imagegen"], "a word of its label starts with it");
        assert_eq!(names("$pull"), ["ship-it"], "its description has it");
        assert_eq!(names("$zz"), Vec::<String>::new());
        assert!(menu("$zz", &skills(), false).is_none(), "no menu when nothing fits");
    }

    #[test]
    fn a_message_that_starts_with_side_or_btw_asks_its_question_in_a_side_chat() {
        assert_eq!(side_question("/side why clamp?"), Some("why clamp?"));
        assert_eq!(side_question("  /btw  what is next \n"), Some("what is next"));
        assert_eq!(side_question("/side"), Some(""));
        assert_eq!(side_question("$btw are we done?"), Some("are we done?"));
        assert_eq!(side_question("/sidebar is broken"), None);
        assert_eq!(side_question("see /side"), None);
    }

    #[test]
    fn side_and_btw_lead_the_menu_at_the_start_of_a_message_of_a_thread_that_can_have_side_chats() {
        let names = |before_cursor: &str, side_chats: bool| -> Vec<String> {
            let menu = menu(before_cursor, &skills(), side_chats);
            menu.map(|menu| menu.rows.into_iter().map(|row| row.name).collect()).unwrap_or_default()
        };
        assert_eq!(names("/", true)[..3], ["side", "btw", "ship-it"]);
        assert_eq!(names("/si", true), ["side", "ship-it"]);
        assert_eq!(names("/", false)[0], "ship-it");
        assert_eq!(names("ask /si", true), ["ship-it"], "only a message that starts with it");
        assert_eq!(names("$si", true), ["side", "ship-it"], "under a dollar too");
        let side = &menu("/", &skills(), true).unwrap().rows[0];
        assert_eq!((side.source, side.source_symbol, side.symbol), ("Motile", "motile", "messages-square"));
    }

    #[test]
    fn the_side_chat_command_a_message_starts_with_is_a_chip_where_the_thread_can_have_side_chats() {
        let chips = |text: &str, side_chats: bool| -> Vec<(u32, u32, String, bool)> {
            let chips = chips(text, &skills(), &Named::default(), side_chats);
            chips.into_iter().map(|chip| (chip.start, chip.len, chip.name, chip.command)).collect()
        };
        assert_eq!(chips(" /btw are we done", true), [(1, 4, "btw".to_string(), true)]);
        assert_eq!(chips("$side then $review", true), [(0, 5, "side".into(), true), (11, 7, "review".into(), false)]);
        assert_eq!(chips("/btw are we done", false), []);
        assert_eq!(chips("/btwx", true), []);
        assert_eq!(chips("ask /btw", true), []);
    }

    #[test]
    fn an_at_lists_the_threads_whose_titles_fit_side_chats_first_then_the_latest() {
        let choice = |id: &str, title: &str, side_chat: bool, updated_at: f64| ThreadChoice {
            id: id.into(),
            title: title.into(),
            link: format!("[{title}](motile://thread/s/{id})"),
            description: "motile".into(),
            side_chat,
            updated_at,
        };
        let threads = [
            choice("t1", "Clamp the width", false, 3.0),
            choice("s1", "Why clamp", true, 1.0),
            choice("t2", "Test names", false, 2.0),
        ];
        let ids = |before_cursor: &str| -> Vec<String> {
            mention_menu(before_cursor, &threads, &[], &[]).unwrap().rows.into_iter().map(|row| row.name).collect()
        };
        assert_eq!(ids("go on with @"), ["s1", "t1", "t2"]);
        assert_eq!(ids("@cl"), ["s1", "t1"]);
        assert_eq!(ids("@test"), ["t2"]);
        let menu = mention_menu("see @cl", &threads, &[], &[]).unwrap();
        assert_eq!(menu.typed, "@cl");
        assert_eq!(menu.rows[0].link.as_deref(), Some("[Why clamp](motile://thread/s/s1)"));
        assert_eq!((menu.rows[1].source, menu.rows[1].symbol), ("Thread", "message-square"));
        assert!(mention_menu("go on", &threads, &[], &[]).is_none());
    }

    #[test]
    fn an_at_lists_the_models_that_fit_before_the_threads_and_picking_one_writes_its_mention() {
        let threads = [ThreadChoice {
            id: "t1".into(),
            title: "Opus review".into(),
            link: "[Opus review](motile://thread/s/t1)".into(),
            description: "motile".into(),
            side_chat: false,
            updated_at: 1.0,
        }];
        let models = [KnownModel {
            agent: motile_protocol::wire::Agent::Claude,
            id: "claude-opus-5-5".into(),
            name: "Claude Opus 5.5".into(),
            contexts: Vec::new(),
        }];
        let menu = mention_menu("have @op", &threads, &models, &[]).unwrap();
        let names: Vec<&str> = menu.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["model:claude-code/claude-opus-5-5", "t1"]);
        assert_eq!(
            (menu.rows[0].label.as_str(), menu.rows[0].description.as_str()),
            ("Claude Opus 5.5", "Claude Code")
        );
        assert_eq!(menu.rows[0].model.as_ref().unwrap().written, "model:claude-code/claude-opus-5-5");
        let threads_only: Vec<String> =
            mention_menu("have @", &threads, &models, &[]).unwrap().rows.into_iter().map(|row| row.name).collect();
        assert_eq!(threads_only, ["t1"]);
    }

    #[test]
    fn an_at_lists_the_servers_that_fit_first_and_picking_one_writes_its_link() {
        let servers = [KnownServer {
            id: "ab12".into(),
            name: "studio".into(),
            icon: "mac-studio".into(),
            os: "macOS 27.2".into(),
        }];
        let menu = mention_menu("run it on @stu", &[], &[], &servers).unwrap();
        assert_eq!(menu.typed, "@stu");
        let server = menu.rows[0].server.as_ref().unwrap();
        assert_eq!(
            (menu.rows[0].label.as_str(), menu.rows[0].description.as_str(), server.icon.as_str()),
            ("studio", "macOS 27.2", "mac-studio")
        );
        assert_eq!(server.written, "[studio](motile://server/ab12)");
        assert!(mention_menu("@", &[], &[], &servers).unwrap().rows.is_empty());
    }
}
