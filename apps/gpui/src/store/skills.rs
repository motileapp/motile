//! The skills that fit the word typed before the composer's cursor, as the Mac app's
//! `Core/Skills.swift` keeps them: the menu, the row lit in it, and the skill picked from it. A
//! word that starts with `@` lists servers, models and threads, whose mentions and links the
//! composer shows as chips too.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::*;
use motile_core::api::Command;
use motile_core::model_mentions::MenuModel;
use motile_core::render::markdown::utf16_len;
use motile_core::render::rows::{ChipModel, ChipQuote, ChipServer, ChipThread, SkillChip};
use motile_core::server_mentions::MenuServer;
use serde::Deserialize;

use super::{ComposerScope, Store};

/// How long the menu's skills may take before the menu says they are loading.
const SKILL_MENU_PATIENCE: Duration = Duration::from_millis(150);

/// The skills that fit the word being typed, as the core ranks them, and that word.
#[derive(Deserialize, Clone, Debug, Default, PartialEq)]
pub struct SkillMenu {
    pub typed: String,
    pub rows: Vec<SkillRow>,
}

#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct SkillRow {
    pub name: String,
    pub label: String,
    pub description: String,
    /// Where it comes from, and Lucide's name for the symbol that says so on its chip, or `motile`
    /// for Motile's mark.
    pub source: String,
    #[serde(default)]
    pub source_symbol: String,
    /// Lucide's name for the row's own symbol.
    pub symbol: String,
    /// The link to the thread it is, which picking it writes in place of the word typed.
    #[serde(default)]
    pub link: Option<String>,
    /// The model it is, whose mention picking it writes in place of the word typed.
    #[serde(default)]
    pub model: Option<MenuModel>,
    /// The server it is, whose mention picking it writes in place of the word typed.
    #[serde(default)]
    pub server: Option<MenuServer>,
    /// The bot a group chat's member row @mentions.
    #[serde(skip)]
    pub member: Option<String>,
}

/// A skill a text names by its `$name`, the side chat command it starts with, a thread it links
/// to, or a reply it quotes or answers, in UTF-16 units of the text.
#[derive(Deserialize, Clone, Debug)]
pub struct SkillSpan {
    pub start: usize,
    pub len: usize,
    pub name: String,
    pub label: String,
    #[serde(default)]
    pub command: bool,
    #[serde(default)]
    pub thread: Option<ChipThread>,
    #[serde(default)]
    pub quote: Option<ChipQuote>,
    #[serde(default)]
    pub member: Option<motile_core::render::rows::ChipMember>,
    #[serde(default)]
    pub model: Option<ChipModel>,
    #[serde(default)]
    pub server: Option<ChipServer>,
}

#[derive(Deserialize, Default)]
struct Chips {
    chips: Vec<SkillSpan>,
    #[serde(default)]
    answering: Option<GroupAnswering>,
}

/// Who answers what is typed in a group chat, when a skill it names changes that, or why not every
/// skill it names runs, as the core says it.
#[derive(Deserialize, Clone, Debug, PartialEq)]
pub struct GroupAnswering {
    pub text: String,
    /// The members it is about, whose faces it shows.
    #[serde(default)]
    pub bots: Vec<String>,
    #[serde(default)]
    pub warning: bool,
}

/// What the composer puts in place of the word typed before its cursor, once: a skill's chip,
/// Motile's own command's, a thread's, a model's or a server's.
#[derive(Clone, Debug, PartialEq)]
pub struct SkillPick {
    pub id: u64,
    pub name: String,
    pub label: String,
    pub kind: PickKind,
    /// The composer it goes in.
    pub scope: ComposerScope,
}

#[derive(Clone, Debug, PartialEq)]
pub enum PickKind {
    Skill,
    Command,
    /// A thread, by the link that names it.
    Thread(String),
    /// A model, by the mention that names it.
    Model(String),
    /// A server, by the link that names it.
    Server(String),
    /// A group chat's member, written as `@name`, by its bot's id.
    Mention(String),
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum SkillKey {
    Up,
    Down,
    /// Picks the lit skill; with none to pick, sends.
    Enter,
    /// Picks the lit skill.
    Tab,
    Dismiss,
}

impl SkillKey {
    pub fn of(keystroke: &Keystroke) -> Option<Self> {
        if keystroke.modifiers.modified() {
            return None;
        }
        Some(match keystroke.key.as_str() {
            "up" => Self::Up,
            "down" => Self::Down,
            "enter" => Self::Enter,
            "tab" => Self::Tab,
            "escape" => Self::Dismiss,
            _ => return None,
        })
    }
}

/// A chip of a text, by bytes of it.
pub type Spanned = (Range<usize>, SkillSpan);

#[derive(Default)]
pub struct Skills {
    /// The composer the menu is of: the last one typed in.
    pub scope: ComposerScope,
    pub menu: Option<SkillMenu>,
    pub highlight: usize,
    pub pick: Option<SkillPick>,
    /// The menu's skills are asked for and haven't come in a moment, the first time on a server.
    pub loading: bool,
    asked: u64,
    answered: u64,
    loading_soon: Option<Task<()>>,
    /// The menu of the word last typed is asked for and hasn't come.
    asking: bool,
    /// A Return or Tab pressed before the menu came, which picks once it has.
    waiting: Option<SkillKey>,
    /// The word whose menu was put away, which stays away until another is typed.
    dismissed: Option<String>,
    /// The text before the cursor the menu was last asked for, while it may be open.
    typed: Option<String>,
    /// A draft the store wrote with its chips, read before it was put in, so that the composer
    /// shows them with the text and never its links as they are written.
    pub chipped: Option<(String, Vec<Spanned>)>,
    /// The main composer's text and the chips of the skills and the command it shows, which the
    /// message sent from it shows at once.
    pub shown: Option<(String, Vec<SkillChip>)>,
    /// Who answers what the open group chat's composer holds, when a skill it names changes that.
    pub answering: Option<GroupAnswering>,
}

impl Store {
    /// The composer's project on its server while it is connected, whose skills its menu offers.
    pub fn composer_skills_key(&self, scope: &ComposerScope) -> Option<(String, String)> {
        let project = self.composer_project(scope)?;
        self.server(Some(&project.server_id)).filter(|server| server.connected())?;
        Some((project.server_id, project.id))
    }

    /// The menu is open, or asked for and on its way.
    pub fn skill_menu_takes_keys(&self) -> bool {
        self.skills.menu.is_some() || self.skills.asking
    }

    /// Has the composer's skills listed before its menu opens, so that it opens with them.
    pub fn prefetch_skills(&mut self, scope: &ComposerScope) {
        let Some((server_id, project_id)) = self.composer_skills_key(scope) else { return };
        self.send(Command::PrefetchSkills { server_id, project_id });
    }

    /// Where the composer's menu and chips come from, as its server, project and account: its
    /// project, or the open bot's or group's chat, which has none and offers its bots' skills and
    /// what its server reaches.
    fn composer_menu_place(&self, scope: &ComposerScope) -> Option<(String, String, String)> {
        if let (Some(project), Some(account)) = (self.composer_project(scope), self.composer_account(scope)) {
            return Some((project.server_id, project.id, account.id));
        }
        if *scope != ComposerScope::Main {
            return None;
        }
        let server_id = match self.selected_bot() {
            Some(bot) => bot.server_id.clone(),
            None => self.selected_group()?.server_id.clone(),
        };
        Some((server_id, String::new(), String::new()))
    }

    /// Asks the core which skills fit the word that ends `before_cursor`, the composer's text up
    /// to its cursor. Only the last answer counts. A composer that has nothing typed doesn't take
    /// the menu from another.
    pub fn read_skill_menu(&mut self, scope: &ComposerScope, before_cursor: &str, cx: &mut Context<Self>) {
        if self.skills.scope != *scope && before_cursor.is_empty() {
            return;
        }
        if self.skills.scope != *scope {
            self.close_skill_menu(cx);
            self.skills.scope = scope.clone();
        }
        if !before_cursor.contains(['$', '/', '@']) {
            self.skills.dismissed = None;
            return self.close_skill_menu(cx);
        }
        let mentions = last_word(before_cursor).starts_with('@');
        if *scope == ComposerScope::Main && self.selected_group().is_some() && mentions {
            return self.show_mention_menu(before_cursor, cx);
        }
        let Some((server_id, project_id, account)) = self.composer_menu_place(scope) else {
            return self.close_skill_menu(cx);
        };
        self.skills.asked += 1;
        self.skills.asking = true;
        self.skills.typed = Some(before_cursor.to_string());
        let asked = self.skills.asked;
        let start = before_cursor.char_indices().rev().nth(199).map_or(0, |(at, _)| at);
        let command = Command::SkillMenu {
            server_id,
            project_id,
            account,
            before_cursor: before_cursor[start..].to_string(),
            thread_id: self.selected_thread().filter(|_| *scope == ComposerScope::Main).map(|thread| thread.id.clone()),
        };
        self.ask(command, move |store, result, cx| {
            if asked != store.skills.asked {
                return;
            }
            store.skills.answered = asked;
            store.skills.loading = false;
            store.skills.asking = false;
            let waiting = store.skills.waiting.take();
            let unpicked = |store: &mut Store, cx: &mut Context<Store>| {
                if waiting == Some(SkillKey::Enter) {
                    let scope = store.skills.scope.clone();
                    store.send_message(&scope, false, cx);
                }
                cx.notify();
            };
            let Ok(answer) = result else { return unpicked(store, cx) };
            let menu: SkillMenu = serde_json::from_value(answer).unwrap_or_default();
            let skills = &mut store.skills;
            if skills.dismissed.as_ref() != Some(&menu.typed) {
                skills.dismissed = None;
            }
            if menu.rows.is_empty() || skills.dismissed.is_some() {
                skills.menu = None;
                return unpicked(store, cx);
            }
            let names = |menu: &SkillMenu| menu.rows.iter().map(|row| row.name.clone()).collect::<Vec<_>>();
            if skills.menu.as_ref().map(names) != Some(names(&menu)) {
                skills.highlight = 0;
            }
            skills.menu = Some(menu);
            if waiting.is_some() {
                store.pick_skill(None, cx);
            }
            cx.notify();
        });
        self.skills.loading_soon = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SKILL_MENU_PATIENCE).await;
            let _ = this.update(cx, |store, cx| {
                let skills = &mut store.skills;
                if asked != skills.asked
                    || skills.answered >= asked
                    || skills.menu.is_some()
                    || skills.dismissed.is_some()
                {
                    return;
                }
                skills.loading = true;
                cx.notify();
            });
        }));
    }

    /// The open group chat's members whose names start with the word typed after an `@`.
    fn show_mention_menu(&mut self, before_cursor: &str, cx: &mut Context<Self>) {
        let menu = self.selected_group().and_then(|group| {
            let rows = group
                .faces
                .iter()
                .map(|face| {
                    let about = self.bot(&face.bot_id).map(|bot| bot.bot.description.clone()).unwrap_or_default();
                    (face.bot_id.clone(), face.name.clone(), about)
                })
                .collect();
            mention_menu(before_cursor, rows)
        });
        if menu.as_ref().map(|menu| &menu.typed) != self.skills.dismissed.as_ref() {
            self.skills.dismissed = None;
        }
        let shown =
            self.skills.menu.as_ref().map(|menu| menu.rows.iter().map(|row| row.name.clone()).collect::<Vec<_>>());
        self.close_skill_menu(cx);
        let Some(menu) = menu.filter(|_| self.skills.dismissed.is_none()) else { return };
        if Some(menu.rows.iter().map(|row| row.name.clone()).collect()) != shown {
            self.skills.highlight = 0;
        }
        self.skills.menu = Some(menu);
        cx.notify();
    }

    /// Asks for the menu again once the skills of its composer's project changed, while a word is
    /// typed that it offers them for.
    pub fn skills_changed(&mut self, server_id: &str, project_id: &str, cx: &mut Context<Self>) {
        let Some(typed) = self.skills.typed.clone() else { return };
        let scope = self.skills.scope.clone();
        let ours = match self.composer_project(&scope) {
            Some(project) => project.server_id == server_id && project.id == project_id,
            None => self.chat_open() && project_id.starts_with("bot:"),
        };
        if !ours {
            return;
        }
        self.read_skill_menu(&scope, &typed, cx);
    }

    pub fn close_skill_menu(&mut self, cx: &mut Context<Self>) {
        self.skills.asked += 1;
        self.skills.typed = None;
        self.skills.asking = false;
        self.skills.waiting = None;
        let loading = std::mem::take(&mut self.skills.loading);
        if self.skills.menu.take().is_some() || loading {
            cx.notify();
        }
    }

    /// What a key does while the menu is open or on its way. Return and Tab pressed before it
    /// came pick once it has.
    pub fn skill_key(&mut self, key: SkillKey, cx: &mut Context<Self>) {
        match key {
            SkillKey::Up => self.move_skill_highlight(-1),
            SkillKey::Down => self.move_skill_highlight(1),
            SkillKey::Enter | SkillKey::Tab if self.skills.menu.is_none() => self.skills.waiting = Some(key),
            SkillKey::Enter | SkillKey::Tab => self.pick_skill(None, cx),
            SkillKey::Dismiss => {
                self.skills.dismissed = self.skills.menu.as_ref().map(|menu| menu.typed.clone());
                self.close_skill_menu(cx);
            }
        }
        cx.notify();
    }

    fn move_skill_highlight(&mut self, step: isize) {
        let Some(count) = self.skills.menu.as_ref().map(|menu| menu.rows.len()).filter(|count| *count > 0) else {
            return;
        };
        let count = count as isize;
        self.skills.highlight = ((self.skills.highlight as isize + step + count) % count) as usize;
    }

    /// Puts the skill at `index`, or the lit one, in place of the word typed.
    pub fn pick_skill(&mut self, index: Option<usize>, cx: &mut Context<Self>) {
        let Some(menu) = &self.skills.menu else { return };
        let Some(row) = menu.rows.get(index.unwrap_or(self.skills.highlight)) else { return };
        let id = self.skills.pick.as_ref().map_or(0, |pick| pick.id) + 1;
        let kind = match (&row.model, &row.link, row.source.as_str()) {
            _ if let Some(bot_id) = &row.member => PickKind::Mention(bot_id.clone()),
            _ if let Some(server) = &row.server => PickKind::Server(server.written.clone()),
            (Some(model), _, _) => PickKind::Model(model.written.clone()),
            (None, Some(link), _) => PickKind::Thread(link.clone()),
            (None, None, "Motile") => PickKind::Command,
            (None, None, _) => PickKind::Skill,
        };
        let (name, label, scope) = (row.name.clone(), row.label.clone(), self.skills.scope.clone());
        self.skills.pick = Some(SkillPick { id, name, label, kind, scope });
        self.close_skill_menu(cx);
        cx.notify();
    }

    /// The chips the main composer shows of `draft`, where they are in `text`, what is sent of it.
    pub fn shown_chips(&self, text: &str, draft: &str) -> Option<Vec<SkillChip>> {
        let (_, chips) = self.skills.shown.as_ref().filter(|(shown, _)| shown == draft)?;
        chips_in(text, draft, chips)
    }

    /// The skills of the composer's agent that `text` names by their `$name`s, the threads it links
    /// to, and in the open thread's composer the side chat command it starts with, as byte ranges
    /// of it with their names and labels.
    pub fn read_skill_spans(
        &mut self,
        scope: &ComposerScope,
        text: String,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Store, Vec<Spanned>, &mut Context<Store>) + 'static,
    ) {
        let Some((server_id, project_id, account)) = self.composer_menu_place(scope).filter(|_| may_have_chips(&text))
        else {
            return then(self, Vec::new(), cx);
        };
        let thread_id =
            self.selected_thread().filter(|_| *scope == ComposerScope::Main).map(|thread| thread.id.clone());
        let command = Command::SkillChips { server_id, project_id, account, text: text.clone(), thread_id };
        self.ask(command, move |store, result, cx| {
            let Ok(answer) = result else { return then(store, Vec::new(), cx) };
            let chips: Chips = serde_json::from_value(answer).unwrap_or_default();
            let spans = chips
                .chips
                .into_iter()
                .filter_map(|span| Some((utf16_range(&text, span.start, span.len)?, span)))
                .collect();
            then(store, spans, cx);
        });
    }
}

impl Store {
    /// Asks who answers the open group chat's draft, as it is written, with its chips' `$name`s.
    pub fn read_answering(&mut self, cx: &mut Context<Self>) {
        let text = self.draft(&ComposerScope::Main);
        let group = self.selected_group().filter(|_| text.contains('$')).map(|group| group.group.clone());
        let Some(group) = group else {
            if self.skills.answering.take().is_some() {
                cx.notify();
            }
            return;
        };
        let command = Command::SkillChips {
            server_id: self.selected_group().map(|view| view.server_id.clone()).unwrap_or_default(),
            project_id: String::new(),
            account: String::new(),
            text: text.clone(),
            thread_id: Some(group.chat_id.clone()),
        };
        self.ask(command, move |store, result, cx| {
            let Ok(answer) = result else { return };
            let still = store.selected_group().is_some_and(|view| view.group.id == group.id);
            if !still || store.draft(&ComposerScope::Main) != text {
                return;
            }
            let chips: Chips = serde_json::from_value(answer).unwrap_or_default();
            if store.skills.answering != chips.answering {
                store.skills.answering = chips.answering;
                cx.notify();
            }
        });
    }
}

/// Whether `text` may have chips: a `$name`, a command it starts with, a thread's link, a quote's
/// or an answer's, or a model's or a server's mention.
pub fn may_have_chips(text: &str) -> bool {
    use motile_protocol::{quotes, server_mentions, thread_links};
    text.contains('$')
        || text.contains("model:")
        || text.trim_start().starts_with('/')
        || [thread_links::SCHEME, quotes::QUOTE, quotes::REPLY, server_mentions::SCHEME]
            .iter()
            .any(|scheme| text.contains(scheme))
}

/// The chips of `draft` where they are in `text`, the draft without the space around it.
fn chips_in(text: &str, draft: &str, chips: &[SkillChip]) -> Option<Vec<SkillChip>> {
    let lead = utf16_len(&draft[..draft.find(text)?]);
    Some(chips.iter().map(|chip| SkillChip { start: chip.start.saturating_sub(lead), ..chip.clone() }).collect())
}

/// The bytes of `text` that `len` UTF-16 units from `start` cover.
pub fn utf16_range(text: &str, start: usize, len: usize) -> Option<Range<usize>> {
    let mut units = 0;
    let mut from = None;
    for (at, character) in text.char_indices().chain(std::iter::once((text.len(), '\0'))) {
        if units == start {
            from = Some(at);
        }
        if units == start + len {
            return Some(from?..at);
        }
        units += character.len_utf16();
    }
    None
}

/// The word that ends `text`, after its last space or line.
fn last_word(text: &str) -> &str {
    text.rsplit(char::is_whitespace).next().unwrap_or_default()
}

/// The members, by name and what each is for, whose names start with the word typed after an `@`
/// that starts a word and ends `before_cursor`.
fn mention_menu(before_cursor: &str, members: Vec<(String, String, String)>) -> Option<SkillMenu> {
    let at = before_cursor.rfind('@')?;
    let typed = &before_cursor[at..];
    let starts_word = before_cursor[..at].chars().next_back().is_none_or(char::is_whitespace);
    if typed.contains(char::is_whitespace) || !starts_word {
        return None;
    }
    let word = typed[1..].to_lowercase();
    let rows: Vec<SkillRow> = members
        .into_iter()
        .filter(|(_, name, _)| name.to_lowercase().starts_with(&word))
        .map(|(bot_id, name, description)| SkillRow {
            label: name.clone(),
            name,
            description,
            source: String::new(),
            source_symbol: String::new(),
            symbol: "bot".into(),
            link: None,
            model: None,
            server: None,
            member: Some(bot_id),
        })
        .collect();
    (!rows.is_empty()).then(|| SkillMenu { typed: typed.to_string(), rows })
}

/// The word that ends at `cursor` when it starts with `$`, `/` or `@`, which what is picked from the
/// menu replaces: what is typed now, which the menu may not have caught up with.
pub fn skill_word(text: &str, cursor: usize) -> Option<Range<usize>> {
    let before = text.get(..cursor)?;
    let start = before
        .char_indices()
        .rfind(|(_, character)| character.is_whitespace())
        .map_or(0, |(at, space)| at + space.len_utf8());
    before[start..].starts_with(['$', '/', '@']).then_some(start..cursor)
}

#[cfg(test)]
mod tests {
    use motile_core::render::rows::SkillChip;

    use super::{chips_in, last_word, may_have_chips, mention_menu, skill_word, utf16_range};

    #[test]
    fn only_a_last_word_that_starts_with_an_at_lists_a_group_chats_members() {
        assert!(last_word("ask @sc").starts_with('@'));
        assert!(last_word("@scout run\n$re").starts_with('$'));
        assert!(!last_word("@scout ").starts_with('@'));
    }

    #[test]
    fn an_at_starting_a_word_lists_the_members_whose_names_start_with_it() {
        let member = |id: &str, name: &str, about: &str| (id.to_string(), name.to_string(), about.to_string());
        let members = || vec![member("b1", "Scout", ""), member("b2", "Ledger", "Books")];
        let names = |menu: Option<super::SkillMenu>| {
            menu.map(|menu| menu.rows.into_iter().map(|row| row.name).collect::<Vec<_>>()).unwrap_or_default()
        };
        assert_eq!(names(mention_menu("ask @", members())), ["Scout", "Ledger"]);
        assert_eq!(names(mention_menu("ask @le", members())), ["Ledger"]);
        assert_eq!(names(mention_menu("mail me@le", members())), Vec::<String>::new());
        assert_eq!(names(mention_menu("@le and", members())), Vec::<String>::new());
    }

    #[test]
    fn a_text_may_have_chips_with_a_dollar_a_leading_slash_or_a_link_to_a_thread_or_a_reply() {
        assert!(may_have_chips("run $review"));
        assert!(may_have_chips("  /side why"));
        assert!(may_have_chips("see [Fix](motile://thread/s1/t1)"));
        assert!(may_have_chips("as [it said](motile://quote/s1/t1/i1)"));
        assert!(may_have_chips("[Fixed it](motile://reply/s1/t1/i1) why?"));
        assert!(may_have_chips("ask model:claude-code/claude-opus-5-5"));
        assert!(may_have_chips("run it on [studio](motile://server/ab12)"));
        assert!(!may_have_chips("see https://motile.app and a/b"));
    }

    #[test]
    fn the_word_a_pick_replaces_starts_with_a_dollar_a_slash_or_an_at() {
        assert_eq!(skill_word("use $re", 7), Some(4..7));
        assert_eq!(skill_word("/re", 3), Some(0..3));
        assert_eq!(skill_word("ask @why", 8), Some(4..8));
        assert_eq!(skill_word("é\n$r", 5), Some(3..5));
        assert_eq!(skill_word("use $re", 3), None);
        assert_eq!(skill_word("use $re ", 8), None, "the word has ended");
    }

    #[test]
    fn the_chips_shown_move_with_the_space_trimmed_off_the_draft() {
        let chip = |start| SkillChip {
            start,
            len: 7,
            name: "review".into(),
            label: "Review".into(),
            command: false,
            thread: None,
            file: None,
            quote: None,
            member: None,
            model: None,
            server: None,
        };
        assert_eq!(chips_in("run $review", "\n  run $review\n", &[chip(7)]), Some(vec![chip(4)]));
        assert_eq!(chips_in("run $review", "\u{3000}run $review", &[chip(5)]), Some(vec![chip(4)]), "in UTF-16 units");
        assert_eq!(chips_in("other", "run $review", &[chip(4)]), None);
    }

    #[test]
    fn utf16_units_are_bytes_of_the_text() {
        assert_eq!(utf16_range("run $pdf", 4, 4), Some(4..8));
        assert_eq!(utf16_range("😀 $pdf", 3, 4), Some(5..9));
        assert_eq!(utf16_range("$pdf", 2, 4), None);
    }
}
