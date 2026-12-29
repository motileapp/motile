//! The skills the composer offers while a word starts with `$` or `/`: those of the composer's
//! agent's account in its project, best match first, and the chips a message's `$name`s become.
//! While a word starts with `@`, the account's other servers, the models of its server and the
//! bots and threads its agent can read, whose mentions and links become chips too; in a group chat
//! its members first.
//! In a bot's chat a skill of its home folder is the bot's, and a group chat offers its members'.
//! Every client shows the same.

use std::borrow::Cow;
use std::ops::Range;

use motile_protocol::skills::{Answering, GOAL, answering, is_name_character, member_skills, unmet_text};
use motile_protocol::wire::{Skill, SkillMention, SkillSource, members_title};
use serde::Serialize;

use crate::bot_mentions::{self, KnownBot};
use crate::bots::groups::MemberView;
use crate::model_mentions::{self, KnownModel, MenuModel};
use crate::render::markdown::utf16_len;
use crate::render::rows::{ChipMember, SkillChip, skill_chips};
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
    /// for Motile's mark. In a group chat, the members that have it when not every one does.
    pub source: Cow<'static, str>,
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
    /// The bot the row is, whose face it shows: a group chat's member, which choosing writes `@`
    /// and its name for, or another bot, whose link it writes.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub member: Option<ChipMember>,
}

/// The models, the servers and the bots a message's chips are named by.
#[derive(Default)]
pub struct Named {
    pub models: Vec<KnownModel>,
    pub servers: Vec<KnownServer>,
    pub bots: Vec<KnownBot>,
}

/// What the `@` menu may offer: a group chat's members, and the bots, servers, models and threads
/// the composer's agent reaches.
#[derive(Clone, Copy)]
pub struct Mentionable<'a> {
    pub members: &'a [MemberView],
    /// Every bot the account has, which says what each member is for.
    pub about: &'a [KnownBot],
    pub bots: &'a [KnownBot],
    pub servers: &'a [KnownServer],
    pub models: &'a [KnownModel],
    pub threads: &'a [ThreadChoice],
    /// In a bot's chat or a group chat, the bots come first; elsewhere last.
    pub bots_first: bool,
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

/// A skill the composer offers.
#[derive(Clone, Debug, PartialEq)]
pub struct Offered {
    pub skill: Skill,
    /// It is a bot's, so one of its home folder is the bot's own, not a project's.
    pub bot: bool,
    /// In a group chat, the members that have it, by name, when not every one does.
    pub holders: Vec<String>,
}

/// The skills of a project's agent, or with `bot` of a bot's.
pub fn offered(skills: &[Skill], bot: bool) -> Vec<Offered> {
    skills.iter().map(|skill| Offered { skill: skill.clone(), bot, holders: Vec::new() }).collect()
}

/// The skills a group chat's members have, by name, each once, with who has it when not all do.
pub fn group_offered(members: &[(String, Vec<Skill>)]) -> Vec<Offered> {
    let mut offered: Vec<Offered> = Vec::new();
    for (name, skills) in members {
        // A member answers in a turn of its own and works towards no goal.
        for skill in skills.iter().filter(|skill| skill.name != GOAL) {
            match offered.iter_mut().find(|offered| offered.skill.name == skill.name) {
                Some(known) => known.holders.push(name.clone()),
                None => offered.push(Offered { skill: skill.clone(), bot: true, holders: vec![name.clone()] }),
            }
        }
    }
    for offer in &mut offered {
        if offer.holders.len() == members.len() {
            offer.holders.clear();
        }
    }
    offered
}

/// Who answers what is typed in a group chat, when a skill changes it: the members that have it,
/// or why no member or not every member it @mentions can run it.
#[derive(Serialize, Debug, PartialEq)]
pub struct AnsweringView {
    pub text: String,
    /// The members it is about, whose faces it shows.
    pub bots: Vec<String>,
    /// Not every skill it names runs.
    pub warning: bool,
}

/// Who answers `text` among the members of a group chat, by id and name, with their skills.
/// `None` when it goes as a message naming no skill would.
pub fn answering_view(text: &str, members: &[(String, String, Vec<Skill>)]) -> Option<AnsweringView> {
    let named: Vec<(String, String)> = members.iter().map(|(id, name, _)| (id.clone(), name.clone())).collect();
    let has = |bot_id: &str, skill: &str| {
        let skills = members.iter().find(|(id, _, _)| id == bot_id).map(|(_, _, skills)| skills.as_slice());
        skills.unwrap_or_default().iter().any(|known| known.name == skill && known.source != SkillSource::System)
    };
    let name_of = |bot_id: &str| named.iter().find(|(id, _)| id == bot_id).map(|(_, name)| name.clone());
    let names = |bot_ids: &[&str]| members_title(&bot_ids.iter().filter_map(|id| name_of(id)).collect::<Vec<_>>());
    match answering(text, &named, has) {
        Answering::Everyone => None,
        Answering::Skilled(bot_ids) => {
            let verb = if bot_ids.len() == 1 { "answers" } else { "answer" };
            let text = format!("{} {verb}", names(&bot_ids));
            Some(AnsweringView { text, bots: bot_ids.iter().map(|id| id.to_string()).collect(), warning: false })
        }
        Answering::Mentioned(bot_ids) => {
            let skills = member_skills(text, &named, has);
            let lacking: Vec<&str> =
                bot_ids.into_iter().filter(|id| skills.iter().any(|skill| !has(id, skill))).collect();
            let missing: Vec<String> = skills
                .iter()
                .filter(|skill| lacking.iter().any(|id| !has(id, skill)))
                .map(|skill| format!("${skill}"))
                .collect();
            if lacking.is_empty() {
                return None;
            }
            let verb = if lacking.len() == 1 { "doesn't" } else { "don't" };
            let text = format!("{} {verb} have {}", names(&lacking), members_title(&missing).replace(" & ", " and "));
            Some(AnsweringView { text, bots: lacking.iter().map(|id| id.to_string()).collect(), warning: true })
        }
        Answering::Unmet(skills) => {
            let text = format!("{}. @mention who should answer.", unmet_text(&skills));
            Some(AnsweringView { text, bots: Vec::new(), warning: true })
        }
    }
}

/// The most threads the `@` menu lists.
const THREADS_LISTED: usize = 8;
const THREAD_SYMBOL: &str = "message-square";
const MODEL_SYMBOL: &str = "cpu";
const SERVER_SYMBOL: &str = "server";
const SERVER_GROUP_SYMBOL: &str = "group";
const BOT_SYMBOL: &str = "bot";

const SIDE_CHAT_SYMBOL: &str = "messages-square";
const FORK_SYMBOL: &str = "git-fork";

/// What a command of Motile's own does with the message that starts with it.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Command {
    SideChat,
    Fork,
}

/// Motile's own commands, `$` in place of `/` too.
const COMMANDS: [(&str, &str, Command); 3] = [
    ("side", "Ask a side question in a side chat", Command::SideChat),
    ("btw", "Ask a side question in a side chat, as /side does", Command::SideChat),
    ("fork", "Go on from the last reply in a new thread", Command::Fork),
];

/// Which of Motile's own commands a thread takes.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub struct Commands {
    pub side_chats: bool,
    pub forks: bool,
}

impl Commands {
    fn takes(self, command: Command) -> bool {
        match command {
            Command::SideChat => self.side_chats,
            Command::Fork => self.forks,
        }
    }
}

/// The question of a message that starts a side chat, `/side <question>` or `/btw <question>`, which
/// may be empty.
pub fn side_question(text: &str) -> Option<&str> {
    asked(text, Command::SideChat)
}

/// The first message of the fork that `/fork <message>` makes, which may be empty.
pub fn fork_message(text: &str) -> Option<&str> {
    asked(text, Command::Fork)
}

fn asked(text: &str, of: Command) -> Option<&str> {
    command(text).filter(|(_, _, command)| *command == of).map(|(range, ..)| text[range.end..].trim())
}

/// The command a message starts with: where it is, and its name.
fn command(text: &str) -> Option<(Range<usize>, &'static str, Command)> {
    let start = text.len() - text.trim_start().len();
    let rest = text[start..].strip_prefix(['/', '$'])?;
    let (name, _, command) = COMMANDS.iter().find(|(name, ..)| {
        rest.strip_prefix(name).is_some_and(|after| after.is_empty() || after.starts_with(char::is_whitespace))
    })?;
    Some((start..start + 1 + name.len(), name, *command))
}

/// Whether the word that ends `before_cursor` is one the composer has a menu for.
pub fn opens_menu(before_cursor: &str) -> bool {
    typed(before_cursor).is_some() || mentioned(before_cursor).is_some()
}

/// The word that ends `before_cursor`, when it starts with `@`.
pub fn mentioned(before_cursor: &str) -> Option<&str> {
    Some(last_word(before_cursor)).filter(|word| word.starts_with('@'))
}

fn last_word(before_cursor: &str) -> &str {
    before_cursor.rsplit(char::is_whitespace).next().unwrap_or_default()
}

/// The word that ends `before_cursor` when it starts with `$` or `/` and could go on to be a
/// skill's name.
pub fn typed(before_cursor: &str) -> Option<&str> {
    let word = last_word(before_cursor);
    let query = word.strip_prefix(['$', '/'])?;
    query.chars().all(is_name_character).then_some(word)
}

/// The menu for `before_cursor`, or `None` when no skill fits what is typed. The `commands` the thread
/// takes come first where they fit.
pub fn menu(before_cursor: &str, offered: &[Offered], commands: Commands) -> Option<Menu> {
    let typed = typed(before_cursor)?;
    let query = typed[1..].to_lowercase();
    // A message is a command's only when it starts with it.
    let at_start = before_cursor.trim_start().len() == typed.len();
    let fitting = COMMANDS.iter().filter(|(name, _, command)| {
        at_start && commands.takes(*command) && (query.is_empty() || fit(name, &query).is_some())
    });
    let commands = fitting.map(|(name, about, command)| MenuRow {
        name: name.to_string(),
        label: name.to_string(),
        description: about.to_string(),
        source: "Motile".into(),
        source_symbol: "motile",
        symbol: match command {
            Command::SideChat => SIDE_CHAT_SYMBOL,
            Command::Fork => FORK_SYMBOL,
        },
        link: None,
        model: None,
        server: None,
        member: None,
    });
    let runs = |offer: &&Offered| at_start || offer.skill.name != GOAL;
    let mut ranked: Vec<(u32, &Offered)> =
        offered.iter().filter(runs).filter_map(|offer| Some((score(&offer.skill, &query)?, offer))).collect();
    ranked.sort_by_key(|(score, offer)| (*score, offer.skill.label.to_lowercase()));
    let rows = ranked.into_iter().map(|(_, offer)| {
        let (source, symbol) = offer_source(offer);
        MenuRow {
            name: offer.skill.name.clone(),
            label: offer.skill.label.clone(),
            description: offer.skill.description.clone(),
            source,
            source_symbol: symbol,
            symbol,
            link: None,
            model: None,
            server: None,
            member: None,
        }
    });
    let rows: Vec<MenuRow> = commands.chain(rows).collect();
    (!rows.is_empty()).then(|| Menu { typed: typed.to_string(), rows })
}

/// Where an offered skill comes from, and its symbol: in a group chat the members that have it
/// when only some do, and in a bot's chat the bot's own for what its home folder has.
fn offer_source(offer: &Offered) -> (Cow<'static, str>, &'static str) {
    match (offer.holders.is_empty(), offer.bot && offer.skill.source == SkillSource::Project) {
        (false, _) => (members_title(&offer.holders).into(), BOT_SYMBOL),
        (true, true) => ("Bot".into(), BOT_SYMBOL),
        (true, false) => (source_label(offer.skill.source).into(), source_symbol(offer.skill.source)),
    }
}

/// The menu while the word that ends `before_cursor` starts with `@`: in a group chat its members
/// whose names start with what follows it; the servers and the models whose names fit it; the
/// threads whose titles do, the open thread's side chats first, then the most recent; and the bots
/// whose names do, first in a chat and last elsewhere. `None` when no word starts with `@`.
pub fn mention_menu(before_cursor: &str, offered: Mentionable<'_>) -> Option<Menu> {
    let typed = mentioned(before_cursor)?;
    let query = typed[1..].to_lowercase();
    let mut ranked: Vec<(u32, &ThreadChoice)> = offered
        .threads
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
    let threads = ranked.into_iter().take(THREADS_LISTED).map(|(_, thread)| {
        let (source, symbol): (Cow<'static, str>, _) = match thread.side_chat {
            true => ("Side chat".into(), SIDE_CHAT_SYMBOL),
            false => ("Thread".into(), THREAD_SYMBOL),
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
            member: None,
        }
    });
    let models = model_mentions::fitting(&query, offered.models).into_iter().map(|model| {
        let written = motile_protocol::model_mentions::written(model.agent, &model.id);
        MenuRow {
            name: written.clone(),
            label: model.name.clone(),
            description: agent_name(model.agent).to_string(),
            source: "Model".into(),
            source_symbol: MODEL_SYMBOL,
            symbol: MODEL_SYMBOL,
            link: None,
            model: Some(MenuModel { agent: model.agent, id: model.id.clone(), written }),
            server: None,
            member: None,
        }
    });
    let servers = server_mentions::fitting(&query, offered.servers).into_iter().map(|server| {
        let (source, symbol) = match server.group {
            true => ("Server Group", SERVER_GROUP_SYMBOL),
            false => ("Server", SERVER_SYMBOL),
        };
        let written = server.written();
        MenuRow {
            name: server.id.clone(),
            label: server.name.clone(),
            description: server.about.clone(),
            source: source.into(),
            source_symbol: symbol,
            symbol,
            link: None,
            model: None,
            server: Some(MenuServer { id: server.id.clone(), icon: server.icon.clone(), written, group: server.group }),
            member: None,
        }
    });
    let members = offered.members.iter().filter(|member| member.name.to_lowercase().starts_with(&query));
    let members = members.map(|member| {
        let description = offered.about.iter().find(|bot| bot.id == member.bot_id).map(|bot| bot.description.clone());
        MenuRow {
            name: member.name.clone(),
            label: member.name.clone(),
            description: description.unwrap_or_default(),
            source: "".into(),
            source_symbol: "",
            symbol: BOT_SYMBOL,
            link: None,
            model: None,
            server: None,
            member: Some(ChipMember {
                bot_id: member.bot_id.clone(),
                name: member.name.clone(),
                drawing: Box::new(member.drawing.clone()),
                color: member.color.to_string(),
                written: None,
            }),
        }
    });
    let bots = bot_mentions::fitting(&query, offered.bots).into_iter().map(|bot| MenuRow {
        name: bot.id.clone(),
        label: bot.name.clone(),
        description: bot.description.clone(),
        source: "Bot".into(),
        source_symbol: BOT_SYMBOL,
        symbol: BOT_SYMBOL,
        link: None,
        model: None,
        server: None,
        member: Some(bot_mentions::offered(bot)),
    });
    let rows = match offered.bots_first {
        true => members.chain(bots).chain(servers).chain(models).chain(threads).collect(),
        false => members.chain(servers).chain(models).chain(threads).chain(bots).collect(),
    };
    Some(Menu { typed: typed.to_string(), rows })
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
        SkillSource::Unknown => 4,
    }
}

fn source_label(source: SkillSource) -> &'static str {
    match source {
        SkillSource::Project => "Project",
        SkillSource::Personal => "Personal",
        SkillSource::Plugin => "Plugin",
        SkillSource::System => "Built in",
        SkillSource::Unknown => "Skill",
    }
}

/// Lucide's name for the symbol.
fn source_symbol(source: SkillSource) -> &'static str {
    match source {
        SkillSource::Project => "folder",
        SkillSource::Personal => "user-round",
        SkillSource::Plugin => "blocks",
        SkillSource::System | SkillSource::Unknown => "box",
    }
}

/// The `$name`s of `text` that are skills of `skills`, the threads it links to and the models and
/// the servers it names, by their names in `named`, as chips. With `side_chats`, the side chat
/// command the text starts with is one too.
pub fn chips(text: &str, skills: &[Skill], named: &Named, commands: Commands) -> Vec<SkillChip> {
    let mentions: Vec<SkillMention> =
        skills.iter().map(|skill| SkillMention { name: skill.name.clone(), label: skill.label.clone() }).collect();
    let mut chips = skill_chips(text, &mentions);
    model_mentions::name(&mut chips, &named.models);
    server_mentions::name(&mut chips, &named.servers);
    bot_mentions::name(&mut chips, &named.bots);
    let Some((range, name, _)) = command(text).filter(|(.., command)| commands.takes(*command)) else {
        return chips;
    };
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
            attachment: None,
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
        menu(before_cursor, &offered(&skills(), false), Commands::default())
            .map(|menu| menu.rows.into_iter().map(|row| row.name).collect())
            .unwrap_or_default()
    }

    #[test]
    fn a_bot_s_own_skill_is_the_bot_s_and_a_group_says_who_has_one_not_all_do() {
        let bot = menu("$", &offered(&skills(), true), Commands::default()).unwrap();
        let ship = bot.rows.iter().find(|row| row.name == "ship-it").unwrap();
        assert_eq!((ship.source.as_ref(), ship.symbol), ("Bot", "bot"));
        let review = bot.rows.iter().find(|row| row.name == "review").unwrap();
        assert_eq!(review.source, "Personal");

        let members = [
            ("Scout".to_string(), skills()),
            ("Ledger".to_string(), vec![skill("review", "review", "", SkillSource::Personal)]),
        ];
        let group = menu("$", &group_offered(&members), Commands::default()).unwrap();
        let sources: Vec<(&str, &str)> =
            group.rows.iter().map(|row| (row.name.as_str(), row.source.as_ref())).collect();
        assert!(sources.contains(&("review", "Personal")), "every member has it");
        assert!(sources.contains(&("ship-it", "Scout")));
        assert_eq!(group.rows.iter().filter(|row| row.name == "review").count(), 1);
    }

    #[test]
    fn a_goal_is_offered_only_where_it_opens_the_message_and_never_in_a_group_chat() {
        let goal = skill("goal", "goal", "Work until it is met", SkillSource::System);
        let has_goal = |before_cursor: &str| {
            let menu = menu(before_cursor, &offered(std::slice::from_ref(&goal), false), Commands::default());
            menu.is_some_and(|menu| menu.rows.iter().any(|row| row.name == "goal"))
        };
        assert!(has_goal("$go") && has_goal(" /goal"));
        assert!(!has_goal("then $go"));
        assert!(group_offered(&[("Scout".to_string(), vec![goal.clone()])]).is_empty());
        let chips = |text: &str| chips(text, std::slice::from_ref(&goal), &Named::default(), Commands::default());
        assert_eq!((chips("$goal all green").len(), chips("reach the $goal").len()), (1, 0));
    }

    #[test]
    fn a_group_s_composer_says_who_a_skill_goes_to_and_what_can_t_run() {
        let members = [
            ("s".to_string(), "Scout".to_string(), vec![skill("review", "review", "", SkillSource::Personal)]),
            ("l".to_string(), "Ledger".to_string(), vec![skill("deploy", "deploy", "", SkillSource::Project)]),
        ];
        assert_eq!(answering_view("hello", &members), None);
        let view = answering_view("$review it", &members).unwrap();
        assert_eq!(
            (view.text.as_str(), view.bots.as_slice(), view.warning),
            ("Scout answers", &["s".to_string()][..], false)
        );
        let view = answering_view("@Ledger $review it", &members).unwrap();
        assert_eq!((view.text.as_str(), view.warning), ("Ledger doesn't have $review", true));
        assert_eq!(answering_view("@Scout $review it", &members), None);
        let view = answering_view("$review then $deploy", &members).unwrap();
        assert_eq!(view.text, "No bot here has both $review and $deploy. @mention who should answer.");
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
    fn only_the_word_being_typed_opens_the_menu() {
        for opens in
            ["/", "$sh", "@", "a pressed/active state, then /si", "mail a@b.co and @yek", "line\n@", "全角\u{3000}@"]
        {
            assert!(opens_menu(opens), "{opens}");
        }
        for stays_shut in
            ["", "pressed/active", "pressed/active state", "a@b.co", "it costs $5 or", "open /Users/me", "/side "]
        {
            assert!(!opens_menu(stays_shut), "{stays_shut}");
        }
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
        assert!(menu("$zz", &offered(&skills(), false), Commands::default()).is_none(), "no menu when nothing fits");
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
    fn a_message_that_starts_with_fork_is_the_forks_first() {
        assert_eq!(fork_message("/fork try it with a queue"), Some("try it with a queue"));
        assert_eq!(fork_message("$fork"), Some(""));
        assert_eq!(fork_message("/forks are fine"), None);
        assert_eq!(fork_message("/side why?"), None);
        assert_eq!(side_question("/fork now"), None);
    }

    #[test]
    fn fork_is_offered_and_a_chip_only_where_the_thread_can_be_forked() {
        let forks = Commands { forks: true, ..Commands::default() };
        let fork = &menu("/fo", &offered(&skills(), false), forks).unwrap().rows[0];
        assert_eq!((fork.name.as_str(), fork.source.as_ref(), fork.symbol), ("fork", "Motile", "git-fork"));
        assert!(
            menu("/fo", &offered(&skills(), false), Commands { side_chats: true, ..Commands::default() }).is_none()
        );
        let chips = |commands| chips("/fork and go on", &skills(), &Named::default(), commands);
        assert_eq!((chips(forks)[0].len, chips(forks)[0].command), (5, true));
        assert!(chips(Commands::default()).is_empty());
    }

    #[test]
    fn side_and_btw_lead_the_menu_at_the_start_of_a_message_of_a_thread_that_can_have_side_chats() {
        let names = |before_cursor: &str, side_chats: bool| -> Vec<String> {
            let commands = Commands { side_chats, ..Commands::default() };
            let menu = menu(before_cursor, &offered(&skills(), false), commands);
            menu.map(|menu| menu.rows.into_iter().map(|row| row.name).collect()).unwrap_or_default()
        };
        assert_eq!(names("/", true)[..3], ["side", "btw", "ship-it"]);
        assert_eq!(names("/si", true), ["side", "ship-it"]);
        assert_eq!(names("/", false)[0], "ship-it");
        assert_eq!(names("ask /si", true), ["ship-it"], "only a message that starts with it");
        assert_eq!(names("$si", true), ["side", "ship-it"], "under a dollar too");
        let commands = Commands { side_chats: true, ..Commands::default() };
        let side = &menu("/", &offered(&skills(), false), commands).unwrap().rows[0];
        assert_eq!((side.source.as_ref(), side.source_symbol, side.symbol), ("Motile", "motile", "messages-square"));
    }

    #[test]
    fn the_side_chat_command_a_message_starts_with_is_a_chip_where_the_thread_can_have_side_chats() {
        let chips = |text: &str, side_chats: bool| -> Vec<(u32, u32, String, bool)> {
            let commands = Commands { side_chats, ..Commands::default() };
            let chips = chips(text, &skills(), &Named::default(), commands);
            chips.into_iter().map(|chip| (chip.start, chip.len, chip.name, chip.command)).collect()
        };
        assert_eq!(chips(" /btw are we done", true), [(1, 4, "btw".to_string(), true)]);
        assert_eq!(chips("$side then $review", true), [(0, 5, "side".into(), true), (11, 7, "review".into(), false)]);
        assert_eq!(chips("/btw are we done", false), []);
        assert_eq!(chips("/btwx", true), []);
        assert_eq!(chips("ask /btw", true), []);
    }

    fn mentionable<'a>(
        threads: &'a [ThreadChoice],
        models: &'a [KnownModel],
        servers: &'a [KnownServer],
    ) -> Mentionable<'a> {
        Mentionable { members: &[], about: &[], bots: &[], servers, models, threads, bots_first: false }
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
            mention_menu(before_cursor, mentionable(&threads, &[], &[]))
                .unwrap()
                .rows
                .into_iter()
                .map(|row| row.name)
                .collect()
        };
        assert_eq!(ids("go on with @"), ["s1", "t1", "t2"]);
        assert_eq!(ids("@cl"), ["s1", "t1"]);
        assert_eq!(ids("@test"), ["t2"]);
        let menu = mention_menu("see @cl", mentionable(&threads, &[], &[])).unwrap();
        assert_eq!(menu.typed, "@cl");
        assert_eq!(menu.rows[0].link.as_deref(), Some("[Why clamp](motile://thread/s/s1)"));
        assert_eq!((menu.rows[1].source.as_ref(), menu.rows[1].symbol), ("Thread", "message-square"));
        assert!(mention_menu("go on", mentionable(&threads, &[], &[])).is_none());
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
        let menu = mention_menu("have @op", mentionable(&threads, &models, &[])).unwrap();
        let names: Vec<&str> = menu.rows.iter().map(|row| row.name.as_str()).collect();
        assert_eq!(names, ["model:claude-code/claude-opus-5-5", "t1"]);
        assert_eq!(
            (menu.rows[0].label.as_str(), menu.rows[0].description.as_str()),
            ("Claude Opus 5.5", "Claude Code")
        );
        assert_eq!(menu.rows[0].model.as_ref().unwrap().written, "model:claude-code/claude-opus-5-5");
        let threads_only: Vec<String> = mention_menu("have @", mentionable(&threads, &models, &[]))
            .unwrap()
            .rows
            .into_iter()
            .map(|row| row.name)
            .collect();
        assert_eq!(threads_only, ["t1"]);
    }

    #[test]
    fn an_at_lists_the_servers_that_fit_first_and_picking_one_writes_its_link() {
        let servers = [KnownServer {
            id: "ab12".into(),
            name: "studio".into(),
            icon: "mac-studio".into(),
            about: "macOS 27.2".into(),
            group: false,
        }];
        let menu = mention_menu("run it on @stu", mentionable(&[], &[], &servers)).unwrap();
        assert_eq!(menu.typed, "@stu");
        let server = menu.rows[0].server.as_ref().unwrap();
        assert_eq!(
            (menu.rows[0].label.as_str(), menu.rows[0].description.as_str(), server.icon.as_str()),
            ("studio", "macOS 27.2", "mac-studio")
        );
        assert_eq!(server.written, "[studio](motile://server/ab12)");
        assert!(mention_menu("@", mentionable(&[], &[], &servers)).unwrap().rows.is_empty());
    }

    #[test]
    fn an_at_lists_a_server_group_that_fits_and_picking_it_writes_the_group_s_link() {
        let minis = KnownServer {
            id: "g-1".into(),
            name: "Minis".into(),
            icon: "group".into(),
            about: "ymini & ymini2".into(),
            group: true,
        };
        let menu = mention_menu("run it on @min", mentionable(&[], &[], &[minis])).unwrap();
        let row = &menu.rows[0];
        let group = row.server.as_ref().unwrap();
        assert_eq!(
            (row.source.as_ref(), row.symbol, row.description.as_str(), group.group),
            ("Server Group", "group", "ymini & ymini2", true)
        );
        assert_eq!(group.written, "[Minis](motile://server-group/g-1)");
    }

    #[test]
    fn an_at_in_a_group_chat_lists_its_members_first_then_the_bots_and_threads_others_reach() {
        use motile_protocol::wire::{BotColor, BotFace, BotShape};
        let face = BotFace { shape: BotShape::Ghost, color: BotColor::default() };
        let bot = |id: &str, name: &str| KnownBot {
            server_id: "s1".into(),
            id: id.into(),
            name: name.into(),
            description: format!("{name} does things"),
            face,
            resting: false,
        };
        let member = MemberView {
            bot_id: "b1".into(),
            name: "Scout".into(),
            drawing: crate::bots::drawing(BotShape::Ghost),
            color: "bot-blue",
        };
        let threads = [ThreadChoice {
            id: "t1".into(),
            title: "Scout's notes".into(),
            link: "[Scout's notes](motile://thread/s1/t1)".into(),
            description: "motile".into(),
            side_chat: false,
            updated_at: 1.0,
        }];
        let about = [bot("b1", "Scout"), bot("b2", "Ledger")];
        let others = [bot("b2", "Ledger")];
        let offered = Mentionable {
            members: &[member],
            about: &about,
            bots: &others,
            threads: &threads,
            bots_first: true,
            ..mentionable(&[], &[], &[])
        };
        let menu = mention_menu("ask @", offered).unwrap();
        let rows: Vec<(&str, &str)> = menu.rows.iter().map(|row| (row.label.as_str(), row.source.as_ref())).collect();
        assert_eq!(rows, [("Scout", ""), ("Ledger", "Bot"), ("Scout's notes", "Thread")]);
        let (scout, ledger) = (menu.rows[0].member.as_ref().unwrap(), menu.rows[1].member.as_ref().unwrap());
        assert_eq!((menu.rows[0].description.as_str(), scout.written.as_deref()), ("Scout does things", None));
        assert_eq!(ledger.written.as_deref(), Some("[Ledger](motile://bot/s1/b2)"));
        let named: Vec<String> = mention_menu("@sc", offered).unwrap().rows.into_iter().map(|row| row.label).collect();
        assert_eq!(named, ["Scout", "Scout's notes"]);
    }

    #[test]
    fn an_at_in_a_thread_lists_the_bots_after_the_threads() {
        use motile_protocol::wire::{BotColor, BotFace, BotShape};
        let face = BotFace { shape: BotShape::Ghost, color: BotColor::default() };
        let bots = [KnownBot {
            server_id: "s1".into(),
            id: "b1".into(),
            name: "Scout".into(),
            description: String::new(),
            face,
            resting: false,
        }];
        let threads = [ThreadChoice {
            id: "t1".into(),
            title: "Fix the build".into(),
            link: "[Fix the build](motile://thread/s1/t1)".into(),
            description: "motile".into(),
            side_chat: false,
            updated_at: 1.0,
        }];
        let offered = Mentionable { bots: &bots, ..mentionable(&threads, &[], &[]) };
        let labels = |offered| -> Vec<String> {
            mention_menu("@", offered).unwrap().rows.into_iter().map(|row| row.label).collect()
        };
        assert_eq!(labels(offered), ["Fix the build", "Scout"]);
        assert_eq!(labels(Mentionable { bots_first: true, ..offered }), ["Scout", "Fix the build"]);
    }
}
