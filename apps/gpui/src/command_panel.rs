//! The panel that opens over the window to start a thread, open one, add a project, choose a
//! project's icon, open a file, search the files, snooze threads or run a command, all from the keyboard. ⌘N and
//! the new-thread button open it on the projects when there is more than one, ⌘K on the commands,
//! ⌘P on the files and ⌘⇧F on the files' contents. The core ranks what the commands' page and Go
//! To offer, with the chats.

use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, Datelike, Local, TimeZone};
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::api::Command;
use motile_core::bots::groups::GroupView;
use motile_core::bots::{BotView, FaceDrawing};
use motile_core::palette::{self, Chats, ItemKind, RowKind};
use motile_core::search::Part;
use motile_protocol::wire::{ContentOptions, GitHubState, Repo, RestartWhen, Speaker};

use crate::format;
use crate::format::capitalized;
use crate::models::{
    FolderListing, Project, ProjectImage, Server, ThreadInfo, ago, interruption_label, last_component, shortened,
    waiting_phrase,
};
use crate::panel::state::{PanelTab, file_symbol};
use crate::store::project_search::{FoundContents, FoundLine, FoundPaths};
use crate::store::settings::{SettingsEntry, SettingsSection};
use crate::store::{AddingProject, ComposerScope, CustomSnooze, PanelPage, PanelRanking, Store};
use crate::theme::{
    Appearance, Colors, ControlSize, IconSize, Layer, Opacity, Radius, ShadowSize, Surface, TextSize, colors,
};
use crate::ui::bot_face::{bot_face, face_color, group_faces};
use crate::ui::parts::{hidden_list_edges, with_edge_fades};
use crate::ui::{ActionButton, InputField, InputVariant, KeyCaps, Spinner, icons, logos};

const WIDTH: f32 = 620.;
const RADIUS: f32 = Radius::XL;
const ROW_HEIGHT: f32 = 52.;
const ONE_LINE_HEIGHT: f32 = 40.;
const ROW_RADIUS: f32 = Radius::MD;
const SIDE_MARGIN: f32 = 8.;
const TITLE_HEIGHT: f32 = 17.;
const DETAIL_HEIGHT: f32 = 15.;
const DOT_GAP: f32 = 6.;
/// A row's icon, beside a title and a detail under it.
const ROW_ICON: IconSize = IconSize::Lg;
const NOTICE_HEIGHT: f32 = 36.;
const SECTION_HEIGHT: f32 = 32.;
/// One section of one row, so that finding nothing takes as much room as finding one thing.
const MIN_HEIGHT: f32 = SECTION_HEIGHT + ROW_HEIGHT + 10.;
const MAX_HEIGHT: f32 = 420.;
/// The room between the toggles of how the contents are searched.
const TOGGLE_GAP: f32 = 2.;
/// A line found in the files, on one line of code.
const CODE_ROW_HEIGHT: f32 = 28.;
/// The column of the found lines' numbers.
const LINE_NUMBER_WIDTH: f32 = 40.;
/// A file's heading over the lines found in it.
const FILE_HEADING_HEIGHT: f32 = 34.;
/// What the folder rule says while there is no folder to search.
const NO_FOLDER: &str = "Open a thread to search its files.";
/// The layer the card is, which its rows, bars and key caps lie on.
const SURFACE: Surface = Surface::Popover;

type Action = Rc<dyn Fn(&mut CommandPanel, &mut Window, &mut Context<CommandPanel>)>;

/// The panels opened so far, which number each one's session with the core.
static SESSIONS: AtomicU64 = AtomicU64::new(0);

enum ItemIcon {
    Symbol(&'static str),
    /// A logo, drawn in the colour of the symbols.
    GitHub,
    Project(Box<Option<Project>>),
    /// The image itself, as the project's icon would show it.
    Image(Box<(ProjectImage, Project)>),
    /// A bot's face, in its colour's token.
    Face(Box<FaceDrawing>, &'static str),
    /// A group chat's members' faces, overlapped.
    Faces(Vec<(FaceDrawing, &'static str)>),
}

struct Item {
    id: String,
    /// What the core knows it by: its id, or the chat's.
    pick: String,
    title: String,
    /// The title in parts, what the search found set off.
    title_parts: Vec<Part>,
    detail: String,
    /// Words it is also found by.
    keywords: Vec<String>,
    /// Shown instead of the detail: what the search found, after what it is.
    found: Option<(String, Vec<Part>)>,
    /// A line found in a file, drawn as code.
    code: Option<Rc<FoundLine>>,
    /// Shown instead of `detail`, between dots.
    detail_parts: Vec<String>,
    /// The detail follows the title on its line.
    one_line: bool,
    icon: ItemIcon,
    /// The digit that runs it with ⌘, or Ctrl off the Mac.
    shortcut: Option<usize>,
    /// The keys of the command it runs, as the shortcuts have them.
    keys: Option<String>,
    /// It leads to another page of the panel.
    keeps_open: bool,
    /// Its place among what can be selected, for moving through with the arrow keys.
    index: Option<usize>,
    /// Said at the row's end, as a warning with `warns`.
    note: Option<String>,
    warns: bool,
    /// It is shown and can't be selected.
    off: bool,
    /// What it started is still going on.
    busy: bool,
    /// Stands in for a row that is on its way, with as many lines of text.
    placeholder_lines: usize,
    /// What ⌘↩, or Ctrl+Enter off the Mac, does instead.
    alternate: Option<Action>,
    action: Action,
}

impl Item {
    fn new(
        id: impl Into<String>,
        title: impl Into<String>,
        detail: impl Into<String>,
        icon: ItemIcon,
        action: impl Fn(&mut CommandPanel, &mut Window, &mut Context<CommandPanel>) + 'static,
    ) -> Self {
        let id = id.into();
        Self {
            pick: id.clone(),
            id,
            title: title.into(),
            title_parts: Vec::new(),
            detail: detail.into(),
            keywords: Vec::new(),
            found: None,
            code: None,
            detail_parts: Vec::new(),
            one_line: false,
            icon,
            shortcut: None,
            keys: None,
            keeps_open: false,
            index: None,
            note: None,
            warns: false,
            off: false,
            busy: false,
            placeholder_lines: 0,
            alternate: None,
            action: Rc::new(action),
        }
    }

    fn keeps_open(mut self) -> Self {
        self.keeps_open = true;
        self
    }

    fn keys(mut self, keys: Option<String>) -> Self {
        self.keys = keys;
        self
    }

    fn placeholder(position: usize, lines: usize) -> Self {
        let mut item = Self::new(format!("placeholder-{position}"), "", "", ItemIcon::Symbol(""), |_, _, _| {});
        item.placeholder_lines = lines;
        item.index = Some(position);
        item
    }

    fn selectable(&self) -> bool {
        !self.off && self.placeholder_lines == 0
    }

    /// A row with only its title, or with its detail on the title's line, is one line tall.
    fn height(&self) -> f32 {
        if self.code.is_some() {
            return CODE_ROW_HEIGHT;
        }
        let title_only = self.placeholder_lines == 0
            && self.detail.is_empty()
            && self.detail_parts.is_empty()
            && self.found.is_none();
        if self.one_line || title_only { ONE_LINE_HEIGHT } else { ROW_HEIGHT }
    }
}

struct Section {
    title: String,
    items: Vec<Item>,
    /// The file the lines under it were found in, under the title.
    file: Option<FileHeading>,
}

struct FileHeading {
    path: String,
    name: String,
    folder: String,
    count: u32,
}

/// A row of the list.
enum Entry {
    /// What is said when nothing was found, in the middle of the height it has.
    Empty(String, f32),
    Title(usize),
    /// The file a section's lines were found in.
    Heading(usize),
    /// An item, by its section and its place in it.
    Row(usize, usize),
    /// What a server refused.
    Notice(String),
    /// The room under the last row.
    End,
}

pub struct CommandPanel {
    store: Entity<Store>,
    pub start: PanelPage,
    /// Which opening of the panel this is, as the store counts them.
    pub opened: u64,
    /// The panel's number with the core, which its rankings are told by.
    session: u64,
    /// What the core last ranked for this page and what is typed, and what it had ranked when the
    /// page was arrived at, which is another page's.
    ranking: Option<Rc<PanelRanking>>,
    earlier_ranking: Option<Rc<PanelRanking>>,
    /// What was last sent to be ranked.
    ranked_signature: u64,
    /// The files whose paths fit what is typed, and the lines that have it. Missing while they are
    /// asked for.
    paths: Option<Rc<FoundPaths>>,
    contents: Option<Rc<FoundContents>>,
    options: ContentOptions,
    pages: Vec<PanelPage>,
    /// The last page names a new bot: the commands' page again, as the store has no page of it.
    naming_bot: bool,
    query: Entity<InputState>,
    highlighted: usize,
    /// The folders under the path typed on the folder page. Missing while they are asked for.
    listing: Option<FolderListing>,
    /// The images that fit the search on the icon page. Missing while they are asked for.
    images: Option<Vec<ProjectImage>>,
    browse_error: Option<String>,
    browses_asked: u64,
    browses_answered: u64,
    copied: bool,
    /// What is offered, as it was last worked out, and whether it has to be worked out again.
    shown: Rc<Vec<Section>>,
    stale: bool,
    /// The list's rows: only the ones on screen are built.
    entries: Rc<Vec<Entry>>,
    list: ListState,
    entries_signature: u64,
    projects_added: u64,
    _subscriptions: Vec<Subscription>,
}

impl CommandPanel {
    pub fn new(store: Entity<Store>, start: PanelPage, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx));
        query.update(cx, |query, cx| query.focus(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&query, window, |this, _, event: &InputEvent, window, cx| {
                if let InputEvent::Change = event {
                    this.query_changed(window, cx);
                }
            }),
            cx.observe_in(&store, window, |this, store, window, cx| {
                let added = store.read(cx).projects_added;
                if added != this.projects_added {
                    this.projects_added = added;
                    return this.close(cx);
                }
                this.follow_github(window, cx);
                this.refresh(cx);
                this.adopt_ranking(cx);
                this.rank(cx);
            }),
        ];
        let projects_added = store.read(cx).projects_added;
        let opened = store.read(cx).panel_opened;
        let mut panel = Self {
            store,
            start: start.clone(),
            opened,
            session: SESSIONS.fetch_add(1, Ordering::Relaxed) + 1,
            ranking: None,
            earlier_ranking: None,
            ranked_signature: 0,
            paths: None,
            contents: None,
            options: ContentOptions::default(),
            pages: vec![start],
            naming_bot: false,
            query,
            highlighted: 0,
            listing: None,
            images: None,
            browse_error: None,
            browses_asked: 0,
            browses_answered: 0,
            copied: false,
            shown: Rc::default(),
            stale: true,
            entries: Rc::default(),
            list: ListState::new(0, ListAlignment::Top, px(ROW_HEIGHT * 4.)),
            entries_signature: 0,
            projects_added,
            _subscriptions: subscriptions,
        };
        panel.arrive(window, cx);
        panel
    }

    fn page(&self) -> PanelPage {
        self.pages.last().cloned().unwrap_or(PanelPage::Commands)
    }

    fn query_text(&self, cx: &App) -> String {
        self.query.read(cx).value().to_string()
    }

    /// Types the text, the cursor after it, which a long path is scrolled to.
    fn set_query(&mut self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        self.query.update(cx, |query, cx| {
            query.set_value(text, window, cx);
            query.set_scroll_offset(point(px(-f32::MAX), px(0.)), cx);
        });
        self.query_changed(window, cx);
    }

    /// What is offered starts over from the first, and the folders under a typed path are asked for.
    fn query_changed(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.store.update(cx, |store, _| {
            store.panel_notice = None;
            store.project_taken = None;
        });
        self.browse(window, cx);
        self.rank(cx);
        self.refresh(cx);
        self.highlighted = self.start_index(cx);
    }

    /// The highlight starts on the first project, past "No project", or on the appearance chosen.
    fn start_index(&mut self, cx: &App) -> usize {
        let sections = self.current(cx);
        let mut items = sections.iter().flat_map(|section| &section.items);
        let first = if self.page() == PanelPage::Appearance {
            items.find(|item| item.note.is_some())
        } else {
            items.find(|item| item.selectable() && !item.one_line)
        };
        first.and_then(|item| item.index).unwrap_or(0)
    }

    fn server_name(&self, id: &str, cx: &App) -> String {
        self.store.read(cx).server(Some(id)).map_or("your server".into(), |server| server.short_name.clone())
    }

    /// What is offered has changed: it is worked out again when it is next needed.
    fn refresh(&mut self, cx: &mut Context<Self>) {
        self.stale = true;
        cx.notify();
    }

    /// What is offered now.
    fn current(&mut self, cx: &App) -> Rc<Vec<Section>> {
        if self.stale {
            self.shown = Rc::new(self.sections(cx));
            self.stale = false;
        }
        self.shown.clone()
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            store.close_panel();
            cx.notify();
        });
    }

    // What is offered

    fn sections(&self, cx: &App) -> Vec<Section> {
        let query = self.query_text(cx);
        let mut narrows = false;
        let section = |title: &str, items: Vec<Item>| Section { title: title.to_string(), items, file: None };
        let sections = match self.page() {
            _ if self.naming_bot => vec![section("New Bot", self.new_bot_items(cx))],
            PanelPage::Projects | PanelPage::DraftProject => {
                narrows = true;
                let mut items = self.project_items(cx);
                items.push(self.add_project());
                vec![section("Without a Project", self.no_project_items("No project", cx)), section("Projects", items)]
            }
            PanelPage::Commands | PanelPage::Threads => self.ranked_sections(cx),
            PanelPage::Servers => {
                narrows = true;
                vec![section("Servers", self.server_items(cx))]
            }
            PanelPage::Sources(id) => {
                narrows = true;
                let title = if self.store.read(cx).live_servers().count() > 1 {
                    format!("Add Project on {}", self.server_name(&id, cx))
                } else {
                    "Add Project".into()
                };
                vec![section(&title, self.source_items(&id, cx))]
            }
            PanelPage::NewProject(id) => match self.taken_items(&id, cx) {
                Some((title, items)) => vec![section(&title, items)],
                None => vec![section("New Project", vec![self.new_project(&id, cx)])],
            },
            PanelPage::Github(id) => vec![section("Your GitHub", self.repo_items(&id, cx))],
            PanelPage::GithubSetup(id) => {
                narrows = true;
                let name = self.server_name(&id, cx);
                let title = if self.store.read(cx).github.get(&id) == Some(&GitHubState::Missing) {
                    format!("GitHub's gh isn't installed on {name}")
                } else {
                    format!("GitHub isn't signed in on {name}")
                };
                vec![section(&title, self.setup_items(&id, cx))]
            }
            PanelPage::Folder(id) => {
                vec![section(&format!("Folders on {}", self.server_name(&id, cx)), self.folder_items(&id, cx))]
            }
            PanelPage::Icon(id) => {
                let name =
                    self.store.read(cx).project(Some(&id)).map_or("the project".into(), |project| project.name.clone());
                vec![section(&format!("Icon for {name}"), self.icon_items(&id, cx))]
            }
            PanelPage::Files => vec![section(&self.folder_name(cx), self.file_items(cx))],
            PanelPage::Contents => self.content_sections(cx),
            PanelPage::Appearance => {
                narrows = true;
                vec![section("Appearance", self.appearance_items(cx))]
            }
            PanelPage::Snooze(snooze) => vec![section("Snooze Until", self.snooze_items(&snooze, &query, cx))],
        };
        let lower = query.to_lowercase();
        let matches = |item: &Item| {
            let text = format!("{} {}", item.title, item.detail).to_lowercase();
            item.placeholder_lines > 0 || lower.split_whitespace().all(|word| text.contains(word))
        };
        let mut index = 0;
        sections
            .into_iter()
            .filter_map(|section| {
                let mut items: Vec<Item> = section.items.into_iter().filter(|item| !narrows || matches(item)).collect();
                if items.is_empty() {
                    return None;
                }
                for item in items.iter_mut().filter(|item| item.selectable()) {
                    item.index = Some(index);
                    index += 1;
                }
                Some(Section { items, ..section })
            })
            .collect()
    }

    /// Whether the core ranks what the page offers.
    fn ranks(&self) -> bool {
        !self.naming_bot && matches!(self.page(), PanelPage::Commands | PanelPage::Threads)
    }

    /// What the commands' page offers to be ranked: its commands, the projects to start a thread
    /// in, and, for a search, its pages' choices and the settings.
    fn offered(&self, cx: &App) -> Vec<(ItemKind, String, Item)> {
        if self.page() != PanelPage::Commands || self.naming_bot {
            return Vec::new();
        }
        let groups = [
            (ItemKind::Command, "This Bot", self.bot_commands(cx)),
            (ItemKind::Command, "This Group", self.group_commands(cx)),
            (ItemKind::Command, "This Thread", self.thread_commands(cx)),
            (ItemKind::Command, "Commands", self.commands(cx)),
            (ItemKind::Project, "New Thread In", self.project_items(cx)),
            (ItemKind::Project, "Without a Project", self.no_project_items("New Thread", cx)),
            (ItemKind::Suggestion, "Suggestions", self.suggestions(cx)),
            (ItemKind::Setting, "Settings", self.setting_items()),
        ];
        groups
            .into_iter()
            .flat_map(|(kind, section, items)| items.into_iter().map(move |item| (kind, section.to_string(), item)))
            .collect()
    }

    /// Asks the core to rank what the page offers for what is typed, unless it has already.
    fn rank(&mut self, cx: &mut Context<Self>) {
        if !self.ranks() {
            return;
        }
        let query = self.query_text(cx);
        let items: Vec<palette::Item> = self
            .offered(cx)
            .into_iter()
            .map(|(kind, section, item)| palette::Item {
                id: item.pick,
                kind,
                section,
                title: item.title,
                keywords: item.keywords,
                detail: item.detail,
            })
            .collect();
        let chats = if self.page() == PanelPage::Threads { Chats::All } else { Chats::Recent };
        let current = self.current_chat(cx);
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        (&query, chats == Chats::All, &current).hash(&mut hasher);
        for item in &items {
            (&item.id, &item.section, &item.title, &item.keywords, &item.detail).hash(&mut hasher);
        }
        let signature = hasher.finish();
        if signature == self.ranked_signature {
            return;
        }
        self.ranked_signature = signature;
        let session = self.session;
        self.store.update(cx, |store, _| store.send(Command::RankPanel { session, query, items, chats, current }));
    }

    /// The thread, bot or group chat shown now, which Recent leaves out.
    fn current_chat(&self, cx: &App) -> Option<String> {
        let store = self.store.read(cx);
        if let Some(bot) = store.selected_bot() {
            return Some(bot.bot.id.clone());
        }
        if let Some(group) = store.selected_group() {
            return Some(group.group.id.clone());
        }
        store.selected_thread().map(|thread| thread.id.clone())
    }

    /// Shows what the core ranked once it is for this page and what is typed now. A new search
    /// starts the highlight over at the first row.
    fn adopt_ranking(&mut self, cx: &mut Context<Self>) {
        let Some(ranking) = self.store.read(cx).panel_ranking.clone() else { return };
        let seen = |kept: &Option<Rc<PanelRanking>>| kept.as_ref().is_some_and(|kept| Rc::ptr_eq(kept, &ranking));
        if !self.ranks() || seen(&self.ranking) || seen(&self.earlier_ranking) {
            return;
        }
        if ranking.session != self.session || ranking.query != self.query_text(cx) {
            return;
        }
        let searched_again = self.ranking.as_ref().is_none_or(|shown| shown.query != ranking.query);
        self.ranking = Some(ranking);
        self.refresh(cx);
        if searched_again {
            self.highlighted = self.start_index(cx);
        }
    }

    /// The sections the core ranked, its rows drawn as what the page offers and as the chats.
    /// Before its first answer, the commands as they are.
    fn ranked_sections(&self, cx: &App) -> Vec<Section> {
        let mut offered = self.offered(cx);
        let Some(ranking) = &self.ranking else {
            offered.retain(|(kind, _, _)| *kind == ItemKind::Command);
            let mut sections: Vec<Section> = Vec::new();
            for (_, title, item) in offered {
                match sections.last_mut() {
                    Some(section) if section.title == title => section.items.push(item),
                    _ => sections.push(Section { title, items: vec![item], file: None }),
                }
            }
            return sections;
        };
        let mut items: std::collections::HashMap<String, Item> =
            offered.into_iter().map(|(_, _, item)| (item.pick.clone(), item)).collect();
        ranking
            .sections
            .iter()
            .map(|section| Section {
                title: section.title.clone(),
                items: section
                    .rows
                    .iter()
                    .filter_map(|row| self.ranked_item(row, &section.title, &mut items, cx))
                    .collect(),
                file: None,
            })
            .collect()
    }

    /// A row the core ranked: one of the page's items, or a chat as Go To draws it, with what the
    /// search found in it set off. A chat found by a message opens at it.
    fn ranked_item(
        &self,
        row: &palette::Row,
        section: &str,
        items: &mut std::collections::HashMap<String, Item>,
        cx: &App,
    ) -> Option<Item> {
        let store = self.store.read(cx);
        let mut item = match row.kind {
            RowKind::Item => items.remove(&row.id)?,
            RowKind::Thread => thread_item(store, store.threads.get(&row.id).filter(|thread| !thread.is_chat())?),
            RowKind::Bot => bot_item(store, store.bot(&row.id).filter(|bot| !bot.deleting)?),
            RowKind::Group => group_item(store, store.group(&row.id)?),
        };
        item.title_parts = row.title.clone();
        if !row.detail.is_empty() {
            item.found = Some((String::new(), row.detail.clone()));
        }
        if row.kind == RowKind::Item {
            return Some(item);
        }
        item.id = format!("{section}:{}", row.id);
        item.pick = row.id.clone();
        if let Some(hint) = &row.hint {
            item.found = Some((format!("{} · ", hint.label), hint.parts.clone()));
        }
        let Some(message) = &row.message else { return Some(item) };
        let speaker = if message.speaker == Speaker::User { "You: " } else { "Agent: " };
        item.found = Some((speaker.to_string(), message.parts.clone()));
        let (thread_id, item_id) = (message.thread_id.clone(), message.item_id.clone());
        item.action = Rc::new(move |this, _, cx| {
            let (query, thread_id) = (this.query_text(cx).trim().to_string(), thread_id.clone());
            let item_id = Some(item_id.clone()).filter(|item_id| !item_id.is_empty());
            this.store.update(cx, |store, cx| {
                store.reveal_thread(thread_id, cx);
                store.light_found(query, item_id, cx);
            });
        });
        Some(item)
    }

    /// What ⌘K offers to a search beside its commands: the appearances, and adding a project on
    /// each connected server when there are several.
    fn suggestions(&self, cx: &App) -> Vec<Item> {
        let mut items: Vec<Item> = Appearance::ALL
            .into_iter()
            .map(|appearance| {
                let title = format!("Appearance: {}", appearance.label());
                let id = format!("appearance-{}", appearance.label().to_lowercase());
                Item::new(id, title, "", ItemIcon::Symbol(appearance_symbol(appearance)), move |this, _, cx| {
                    this.store.update(cx, |store, _| store.prefs.set("appearance", appearance))
                })
            })
            .collect();
        let store = self.store.read(cx);
        let servers: Vec<&Server> = store.live_servers().filter(|server| server.connected()).collect();
        if servers.len() > 1 {
            items.extend(servers.into_iter().map(|server| {
                let id = server.id.clone();
                Item::new(
                    format!("add-project-on-{}", server.id),
                    format!("Add Project on {}", server.short_name),
                    "",
                    ItemIcon::Symbol("folder-plus"),
                    move |this, window, cx| this.open(PanelPage::Sources(id.clone()), window, cx),
                )
                .keeps_open()
            }));
        }
        items
    }

    /// Every group of the settings, opened as the settings' search opens what it found.
    fn setting_items(&self) -> Vec<Item> {
        SettingsEntry::groups()
            .map(|entry| {
                let section = entry.section.title();
                let keywords =
                    entry.keywords.split_whitespace().map(str::to_string).chain([section.to_string()]).collect();
                let mut item = Item::new(
                    format!("setting-{}", entry.id),
                    entry.title.clone(),
                    section,
                    ItemIcon::Symbol(entry.section.symbol()),
                    move |this, _, cx| this.store.update(cx, |store, cx| store.open_settings_found(&entry, cx)),
                );
                item.keywords = keywords;
                item
            })
            .collect()
    }

    fn appearance_items(&self, cx: &App) -> Vec<Item> {
        let current = self.store.read(cx).prefs.get::<Appearance>("appearance").unwrap_or_default();
        Appearance::ALL
            .into_iter()
            .map(|appearance| {
                let mut item = Item::new(
                    format!("appearance-{}", appearance.label().to_lowercase()),
                    appearance.label(),
                    "",
                    ItemIcon::Symbol(appearance_symbol(appearance)),
                    move |this, _, cx| this.store.update(cx, |store, _| store.prefs.set("appearance", appearance)),
                );
                item.note = (appearance == current).then(|| "Current".to_string());
                item
            })
            .collect()
    }

    /// When what is written may mean, then the calendar.
    fn snooze_items(&self, snooze: &CustomSnooze, text: &str, cx: &App) -> Vec<Item> {
        let times = self.store.read(cx).snooze_times();
        let suggestions = motile_core::snooze::suggestions(text, &times, Local::now());
        let suggested = suggestions.into_iter().enumerate().map(|(index, suggestion)| {
            let (CustomSnooze { thread_ids, from_sidebar }, until) = (snooze.clone(), suggestion.until);
            let mut item = Item::new(
                format!("snooze-{index}"),
                suggestion.title,
                "",
                ItemIcon::Symbol("alarm-clock"),
                move |this, _, cx| {
                    this.store.update(cx, |store, cx| store.snooze(&thread_ids, until, from_sidebar, cx));
                },
            );
            item.note = Some(snooze_when(until));
            item
        });
        let snooze = snooze.clone();
        let calendar = Item::new("snooze-date", "Pick a Date", "", ItemIcon::Symbol("calendar"), move |this, _, cx| {
            this.store.update(cx, |store, _| store.snooze_date = Some(snooze.clone()));
        });
        suggested.chain([calendar]).collect()
    }

    /// The name of the folder the file searches look into: its project's, or the bot's.
    fn folder_name(&self, cx: &App) -> String {
        let store = self.store.read(cx);
        let Some(folder) = store.search_folder() else { return "Files".into() };
        store.project(Some(&folder.project_id)).map_or(folder.name, |project| project.name.clone())
    }

    /// The files whose paths fit what is typed, each opened in the right panel.
    fn file_items(&self, cx: &App) -> Vec<Item> {
        if self.store.read(cx).search_folder().is_none() {
            return Vec::new();
        }
        let Some(paths) = &self.paths else {
            if self.browse_error.is_some() {
                return Vec::new();
            }
            return (0..8).map(|position| Item::placeholder(position, 2)).collect();
        };
        paths
            .files
            .iter()
            .map(|file| {
                let path = file.path.clone();
                let mut item = Item::new(
                    format!("file-{}", file.path),
                    file.name.iter().map(|part| part.text.as_str()).collect::<String>(),
                    String::new(),
                    ItemIcon::Symbol(file_symbol(&file.path)),
                    move |this, _, cx| this.open_file(path.clone(), None, cx),
                );
                item.title_parts = file.name.clone();
                if !file.folder.is_empty() {
                    item.found = Some((String::new(), file.folder.clone()));
                }
                item
            })
            .collect()
    }

    /// The files that have what is typed, each under its heading with the lines found in it.
    fn content_sections(&self, cx: &App) -> Vec<Section> {
        if self.store.read(cx).search_folder().is_none() || self.query_text(cx).trim().is_empty() {
            return Vec::new();
        }
        let Some(contents) = &self.contents else {
            if self.browse_error.is_some() {
                return Vec::new();
            }
            let placeholders = (0..8).map(|position| Item::placeholder(position, 1)).collect();
            return vec![Section { title: String::new(), items: placeholders, file: None }];
        };
        let folder = self.folder_name(cx);
        let files = contents.files.iter().enumerate().map(|(position, file)| {
            let items = file
                .lines
                .iter()
                .map(|line| {
                    let (path, number) = (file.path.clone(), line.line);
                    let mut item = Item::new(
                        format!("line-{}:{}", file.path, line.line),
                        line.text.clone(),
                        "",
                        ItemIcon::Symbol(""),
                        move |this, _, cx| this.open_file(path.clone(), Some(number), cx),
                    );
                    item.code = Some(Rc::new(line.clone()));
                    item
                })
                .collect();
            let heading = FileHeading {
                path: file.path.clone(),
                name: file.name.clone(),
                folder: file.folder.clone(),
                count: file.count,
            };
            let title = if position == 0 { folder.clone() } else { String::new() };
            Section { title, items, file: Some(heading) }
        });
        files.collect()
    }

    /// Opens the file in the right panel, at its line when it has one.
    fn open_file(&mut self, path: String, line: Option<u32>, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            store.show_file(path, line.map(|line| (line, line)), None);
            cx.notify();
        });
    }

    /// The projects, each once, the one the open thread works in first, then by when a thread
    /// last started.
    fn projects(&self, cx: &App) -> Vec<Project> {
        let store = self.store.read(cx);
        let mut projects: Vec<Project> =
            store.pickable_projects().into_iter().filter(|project| !project.no_project).cloned().collect();
        let current = store.composer_project(&ComposerScope::Main).map(|project| project.key);
        if let Some(index) = projects.iter().position(|project| Some(&project.key) == current.as_ref()) {
            let current = projects.remove(index);
            projects.insert(0, current);
        }
        projects
    }

    /// The servers that have the project, by their short names.
    fn server_names(&self, project: &Project, cx: &App) -> String {
        let store = self.store.read(cx);
        let names: Vec<&str> = store
            .copies(&project.key)
            .into_iter()
            .filter_map(|copy| store.server(Some(&copy.server_id)).map(|server| server.short_name.as_str()))
            .collect();
        names.join(", ")
    }

    fn project_items(&self, cx: &App) -> Vec<Item> {
        let on_projects = matches!(self.page(), PanelPage::Projects | PanelPage::DraftProject);
        let pick = self.pick_project();
        self.projects(cx)
            .into_iter()
            .enumerate()
            .map(|(position, project)| {
                let servers = self.server_names(&project, cx);
                let location = project.path.clone();
                let parts =
                    if servers.is_empty() { vec![location.clone()] } else { vec![servers.clone(), location.clone()] };
                let id = project.id.clone();
                let mut item = Item::new(
                    format!("project-{}", project.key),
                    project.name.clone(),
                    format!("{servers} {location}"),
                    ItemIcon::Project(Box::new(Some(project))),
                    move |this, _, cx| pick(this, id.clone(), cx),
                );
                item.detail_parts = parts;
                item.shortcut = (position < 9 && on_projects).then_some(position + 1);
                item
            })
            .collect()
    }

    /// What picking a project does: the draft page moves the open draft to it, the others start a
    /// thread in it.
    fn pick_project(&self) -> fn(&mut Self, String, &mut Context<Self>) {
        if self.page() == PanelPage::DraftProject {
            |this, id, cx| this.store.update(cx, |store, cx| store.set_new_thread_project(Some(id), cx))
        } else {
            |this, id, cx| this.store.update(cx, |store, cx| store.start_new_thread(Some(id), cx))
        }
    }

    /// "No project", once for every server.
    fn no_project_items(&self, title: &str, cx: &App) -> Vec<Item> {
        let Some(project) = self.store.read(cx).preferred_copy(Project::NO_PROJECT_KEY).cloned() else {
            return Vec::new();
        };
        let servers = self.server_names(&project, cx);
        let id = project.id.clone();
        let pick = self.pick_project();
        let mut item = Item::new(
            format!("project-{}", project.key),
            title,
            servers.clone(),
            ItemIcon::Project(Box::new(Some(project))),
            move |this, _, cx| pick(this, id.clone(), cx),
        );
        if !servers.is_empty() {
            item.detail_parts = vec![servers];
        }
        item.one_line = true;
        vec![item]
    }

    fn add_project(&self) -> Item {
        Item::new(
            "add-project",
            "Add Project",
            "A new one, one of your GitHub's or a folder",
            ItemIcon::Symbol("folder-plus"),
            |this, window, cx| {
                let page = this.store.read(cx).add_project_page();
                this.open(page, window, cx);
            },
        )
        .keeps_open()
    }

    /// The servers a project can be added on: the open thread's first, the offline ones last.
    fn server_items(&self, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        let current = store.composer_server(&ComposerScope::Main).map(|server| server.id.clone());
        let rank = |server: &Server| {
            if !server.connected() {
                2
            } else if Some(&server.id) == current.as_ref() {
                0
            } else {
                1
            }
        };
        let mut servers: Vec<(usize, &Server)> = store.live_servers().enumerate().collect();
        servers.sort_by_key(|(position, server)| (rank(server), *position));
        servers
            .into_iter()
            .map(|(_, server)| {
                let projects = store.projects.iter().filter(|project| project.server_id == server.id).count();
                let detail = match (server.connected(), projects) {
                    (false, _) => server.offline_word().to_string(),
                    (true, 1) => "1 project".to_string(),
                    (true, count) => format!("{count} projects"),
                };
                let id = server.id.clone();
                let mut item = Item::new(
                    format!("server-{}", server.id),
                    server.short_name.clone(),
                    detail,
                    ItemIcon::Symbol(server.icon),
                    move |this, window, cx| this.open(PanelPage::Sources(id.clone()), window, cx),
                )
                .keeps_open();
                item.off = !server.connected();
                item
            })
            .collect()
    }

    /// GitHub comes last while it still needs setting up on the server.
    fn source_items(&self, id: &str, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        let name = self.server_name(id, cx);
        let folder_id = id.to_string();
        let folder = Item::new(
            "source-folder",
            "Local Folder",
            format!("Browse the folders on {name}"),
            ItemIcon::Symbol("folder"),
            move |this, window, cx| this.open(PanelPage::Folder(folder_id.clone()), window, cx),
        )
        .keeps_open();
        if !store.starts_projects(store.server(Some(id))) {
            return vec![folder];
        }
        let new_id = id.to_string();
        let new = Item::new(
            "source-new",
            "New Project",
            "Start a new Git repository from a name",
            ItemIcon::Symbol("square-plus"),
            move |this, window, cx| this.open(PanelPage::NewProject(new_id.clone()), window, cx),
        )
        .keeps_open();
        let Some(state) = store.github.get(id).copied() else { return vec![new, Item::placeholder(0, 2), folder] };
        let github_id = id.to_string();
        let mut github =
            Item::new("source-github", "Your GitHub", "Clone one of your repositories", ItemIcon::GitHub, {
                move |this, window, cx| {
                    let page = if state == GitHubState::Ready {
                        PanelPage::Github(github_id.clone())
                    } else {
                        PanelPage::GithubSetup(github_id.clone())
                    };
                    this.open(page, window, cx)
                }
            })
            .keeps_open();
        if state == GitHubState::Ready {
            return vec![new, github, folder];
        }
        github.note = Some("Setup required".into());
        github.warns = true;
        vec![new, folder, github]
    }

    fn new_project(&self, id: &str, cx: &App) -> Item {
        let name = self.query_text(cx).trim().to_string();
        let title = if name.is_empty() { "Name the Project".to_string() } else { format!("Create {name}") };
        let detail = self.new_repository_detail(id, cx);
        let server = id.to_string();
        let typed = name.clone();
        let mut item = Item::new("create", title, detail, ItemIcon::Symbol("square-plus"), move |this, _, cx| {
            let (name, server) = (typed.clone(), server.clone());
            this.store.update(cx, |store, _| store.new_project_named(name, &server));
        })
        .keeps_open();
        item.off = name.is_empty();
        item.busy = self.store.read(cx).adding_project == Some(AddingProject { server_id: id.to_string(), name });
        item
    }

    fn new_repository_detail(&self, id: &str, cx: &App) -> String {
        let folder = self.store.read(cx).server(Some(id)).map_or("~/projects".into(), Server::projects_folder_label);
        format!("A new Git repository in {folder} on {}", self.server_name(id, cx))
    }

    /// What the server said is in the new project's folder, and what can be done instead: open
    /// the project that is there or add the folder as one, or make the project under a free name.
    fn taken_items(&self, id: &str, cx: &App) -> Option<(String, Vec<Item>)> {
        let store = self.store.read(cx);
        let taken = store.project_taken.clone().filter(|taken| taken.server_id == id)?;
        let home = store.server(Some(id)).map(|server| server.home.clone()).unwrap_or_default();
        let name = taken.name();
        let path = shortened(&taken.path, &home);
        let there = match taken.project_id.clone() {
            Some(project_id) => {
                let project = store.project(Some(&project_id)).cloned();
                Item::new(
                    "open-taken",
                    format!("Open {name}"),
                    path,
                    ItemIcon::Project(Box::new(project)),
                    move |this, _, cx| {
                        let project_id = project_id.clone();
                        this.store.update(cx, |store, cx| store.open_taken_project(&project_id, cx));
                    },
                )
            }
            None => {
                let (server, folder) = (id.to_string(), taken.path.clone());
                Item::new(
                    "add-taken",
                    format!("Add {name}"),
                    path,
                    ItemIcon::Symbol("folder-plus"),
                    move |this, _, cx| {
                        let (server, folder) = (server.clone(), folder.clone());
                        this.store.update(cx, |store, cx| store.add_project_at(&server, folder, cx));
                    },
                )
            }
        };
        let (server, free_name) = (id.to_string(), taken.free_name.clone());
        let create = Item::new(
            "create-free",
            format!("Create {free_name}"),
            self.new_repository_detail(id, cx),
            ItemIcon::Symbol("square-plus"),
            move |this, window, cx| {
                let (name, server) = (free_name.clone(), server.clone());
                this.set_query(name.clone(), window, cx);
                this.store.update(cx, |store, _| store.new_project_named(name, &server));
            },
        )
        .keeps_open();
        Some((taken.new_project_message(&home), vec![there, create]))
    }

    fn repo_items(&self, id: &str, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        let Some(repos) = store.repos.get(id) else {
            if store.repo_errors.contains_key(id) {
                return Vec::new();
            }
            return (0..8).map(|position| Item::placeholder(position, 2)).collect();
        };
        let clone = |name: &str, title: String, detail: String, symbol: &'static str| {
            let (repo, server) = (name.to_string(), id.to_string());
            Item::new(format!("repo-{name}"), title, detail, ItemIcon::Symbol(symbol), move |this, _, cx| {
                let (repo, server) = (repo.clone(), server.clone());
                this.store.update(cx, |store, cx| store.clone_repo(repo, None, &server, cx));
            })
        };
        let typed = self.query_text(cx).trim().to_string();
        let mut items: Vec<Item> = found(repos, &typed.to_lowercase())
            .into_iter()
            .map(|repo| {
                let mut item =
                    clone(&repo.name, repo.name.clone(), repo.description.clone().unwrap_or_default(), "book-marked");
                item.note = repo.private.then(|| "Private".to_string());
                item
            })
            .collect();
        // A repository that isn't listed is cloned by its name.
        let listed = repos.iter().any(|repo| repo.name.eq_ignore_ascii_case(&typed));
        if !listed && is_repo_name(&typed) {
            items.push(clone(
                &typed,
                format!("Clone {typed}"),
                "A repository that isn't in your list".into(),
                "circle-arrow-down",
            ));
        }
        items
    }

    fn setup_items(&self, id: &str, cx: &App) -> Vec<Item> {
        let name = self.server_name(id, cx);
        let server = id.to_string();
        let check = Item::new(
            "check-github",
            "Check Again",
            "Once that is done",
            ItemIcon::Symbol("rotate-cw"),
            move |this, _, cx| {
                let server = server.clone();
                this.store.update(cx, |store, _| store.read_github(&server));
            },
        )
        .keeps_open();
        if self.store.read(cx).github.get(id) == Some(&GitHubState::Missing) {
            let install = Item::new(
                "install-gh",
                "Open cli.github.com",
                format!("Install gh on {name}, then run gh auth login there"),
                ItemIcon::Symbol("square-arrow-out-up-right"),
                |_, _, cx| cx.open_url("https://cli.github.com"),
            )
            .keeps_open();
            return vec![install, check];
        }
        let copy = Item::new(
            "copy-login",
            if self.copied { "Copied" } else { "Copy gh auth login" },
            format!("Run it in a terminal on {name}"),
            ItemIcon::Symbol(if self.copied { "check" } else { "copy" }),
            |this, _, cx| {
                cx.write_to_clipboard(ClipboardItem::new_string("gh auth login".into()));
                this.copied = true;
                this.refresh(cx);
            },
        )
        .keeps_open();
        vec![copy, check]
    }

    /// The folder that is typed, the one above it, and the folders in it.
    fn folder_items(&self, id: &str, cx: &App) -> Vec<Item> {
        let Some(listing) = &self.listing else {
            if self.browse_error.is_some() {
                return Vec::new();
            }
            return (0..8).map(|position| Item::placeholder(position, 1)).collect();
        };
        let store = self.store.read(cx);
        let projects: Vec<&str> = store
            .projects
            .iter()
            .filter(|project| project.server_id == id)
            .map(|project| project.path.as_str())
            .collect();
        let query = self.query_text(cx);
        let mut items = Vec::new();
        if query.ends_with('/') || query == "~" {
            let (server, path) = (id.to_string(), listing.path.clone());
            items.push(Item::new(
                "add-here",
                "Add This Folder",
                listing.typed.clone(),
                ItemIcon::Symbol("folder-plus"),
                move |this, _, cx| {
                    let (server, path) = (server.clone(), path.clone());
                    this.store.update(cx, |store, cx| store.add_project_at(&server, path, cx));
                },
            ));
            if let Some(parent) = listing.parent.clone() {
                items.push(
                    Item::new("parent", "..", "", ItemIcon::Symbol("corner-left-up"), move |this, window, cx| {
                        this.set_query(parent.clone(), window, cx)
                    })
                    .keeps_open(),
                );
            }
        }
        for folder in &listing.folders {
            let typed = folder.typed.clone();
            let mut item = Item::new(
                folder.path.clone(),
                folder.name.clone(),
                "",
                ItemIcon::Symbol("folder"),
                move |this, window, cx| this.set_query(typed.clone(), window, cx),
            )
            .keeps_open();
            item.note = projects.contains(&folder.path.as_str()).then(|| "Project".to_string());
            let (server, path) = (id.to_string(), folder.path.clone());
            item.alternate = Some(Rc::new(move |this, _, cx| {
                let (server, path) = (server.clone(), path.clone());
                this.store.update(cx, |store, cx| store.add_project_at(&server, path, cx));
            }));
            items.push(item);
        }
        items
    }

    /// The icon found in the project's folder, then the images in it that fit the search.
    fn icon_items(&self, id: &str, cx: &App) -> Vec<Item> {
        let Some(project) = self.store.read(cx).project(Some(id)).cloned() else { return Vec::new() };
        let Some(images) = &self.images else {
            if self.browse_error.is_some() {
                return Vec::new();
            }
            return (0..8).map(|position| Item::placeholder(position, 2)).collect();
        };
        let set_icon = |path: Option<String>| {
            let project = project.clone();
            move |this: &mut CommandPanel, _: &mut Window, cx: &mut Context<CommandPanel>| {
                let (project, path) = (project.clone(), path.clone());
                this.store.update(cx, |store, _| store.set_icon(&project, path));
            }
        };
        let mut items = Vec::new();
        if self.query_text(cx).is_empty() {
            items.push(Item::new(
                "folder-icon",
                "Use the Icon in Its Folder",
                project.path.clone(),
                ItemIcon::Symbol("undo-2"),
                set_icon(None),
            ));
        }
        for image in images {
            let folder = if image.folder.is_empty() {
                project.name.clone()
            } else {
                format!("{}/{}", project.name, image.folder)
            };
            items.push(Item::new(
                image.path.clone(),
                image.name.clone(),
                folder,
                ItemIcon::Image(Box::new((image.clone(), project.clone()))),
                set_icon(Some(image.path.clone())),
            ));
        }
        items
    }

    /// What can be done with the open thread.
    fn thread_commands(&self, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        let Some(thread) = store.changeable_thread().filter(|thread| !thread.is_chat()) else { return Vec::new() };
        let mut items = Vec::new();
        if store.right_panel.shown_agent.is_none() {
            let find =
                Item::new("find", "Search in Thread", String::new(), ItemIcon::Symbol("search"), |this, _, cx| {
                    this.store.update(cx, |store, cx| store.open_find(None, None, cx))
                });
            items.push(find.keys(store.shortcuts.label("find.open")));
        }
        if store.starts_side_chats() {
            items.push(Item::new(
                "new-side-chat",
                "New Side Chat",
                String::new(),
                ItemIcon::Symbol("messages-square"),
                |this, _, cx| {
                    this.store.update(cx, |store, cx| {
                        store.start_side_chat(cx);
                        cx.notify();
                    })
                },
            ));
        }
        if thread.can_fork() {
            let thread_id = thread.id.clone();
            items.push(Item::new(
                "fork",
                "Fork",
                "Go on from the last reply in a new thread".to_string(),
                ItemIcon::Symbol("git-fork"),
                move |this, _, cx| this.store.update(cx, |store, _| store.fork(&thread_id, None)),
            ));
        }
        if let Some(source) = thread.merges_into.as_ref().and_then(|id| store.threads.get(id)) {
            let thread_id = thread.id.clone();
            items.push(Item::new(
                "merge-back",
                "Merge Back",
                source.title.clone(),
                ItemIcon::Symbol("git-merge"),
                move |this, _, cx| this.store.update(cx, |store, _| store.merge_back(&thread_id)),
            ));
        }
        if thread.busy() {
            let stop =
                Item::new("stop", "Stop the Agent", String::new(), ItemIcon::Symbol("circle-stop"), |this, _, cx| {
                    this.store.update(cx, |store, cx| store.stop_thread(cx))
                });
            items.push(stop.keys(store.shortcuts.label("thread.stop")));
            return items;
        }
        items.extend(Self::project_moves(store, thread));
        if thread.interruption.is_some() {
            items.push(Item::new(
                "continue",
                "Continue the Agent",
                String::new(),
                ItemIcon::Symbol("play"),
                |this, _, cx| this.store.update(cx, |store, _| store.continue_thread()),
            ));
        }
        let archived = thread.is_archived();
        if !archived && thread.waits_on_agents() {
            return items;
        }
        for server in store.move_targets(thread) {
            let (thread_id, to) = (thread.id.clone(), server.id.clone());
            let online = server.connected();
            let mut item = Item::new(
                format!("move-to-{}", server.id),
                format!("Move to {}", server.short_name),
                if online { String::new() } else { server.offline_word().to_string() },
                ItemIcon::Symbol("arrow-right-left"),
                move |this, _, cx| {
                    this.store.update(cx, |store, cx| {
                        store.ask_to_move(&thread_id, &to);
                        cx.notify();
                    })
                },
            );
            item.off = !online;
            items.push(item);
        }
        let mark = Item::new(
            "done",
            if archived { "Unarchive" } else { "Archive" },
            String::new(),
            ItemIcon::Symbol(if archived { "archive-restore" } else { "archive" }),
            |this, _, cx| this.store.update(cx, |store, cx| store.toggle_archived(cx)),
        );
        items.push(mark.keys(store.shortcuts.label("thread.done")));
        items
    }

    /// Moving the open, idle thread between its server's projects and No project.
    fn project_moves(store: &Store, thread: &ThreadInfo) -> Vec<Item> {
        if !store.moves_between_projects(thread) {
            return Vec::new();
        }
        let Some(project) = store.project(Some(&thread.project_id)) else { return Vec::new() };
        let action = |id: String, title: String, icon, act: Box<dyn Fn(&mut Store)>| {
            Item::new(id, title, String::new(), ItemIcon::Symbol(icon), move |this, _, cx| {
                this.store.update(cx, |store, cx| {
                    act(store);
                    cx.notify();
                })
            })
        };
        let thread_id = thread.id.clone();
        if !project.no_project {
            let act = Box::new(move |store: &mut Store| store.continue_without_project(&thread_id));
            return vec![action("no-project".into(), "Continue Without Project".into(), "folder", act)];
        }
        let mut items = Vec::new();
        if store.turns_into_project(thread) {
            let id = thread_id.clone();
            let act = Box::new(move |store: &mut Store| store.turn_into_project(&id));
            items.push(action("turn-into-project".into(), "Turn into Project".into(), "folder-plus", act));
        }
        for target in store.project_targets(thread) {
            let (id, project_id) = (thread_id.clone(), target.id.clone());
            let act = Box::new(move |store: &mut Store| store.move_to_project(&id, &project_id));
            let title = format!("Move to Project {}", target.name);
            items.push(action(format!("move-project-{}", target.id), title, "folder", act));
        }
        items
    }

    /// Opens the page that names a new bot.
    fn name_bot(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pages.push(PanelPage::Commands);
        self.naming_bot = true;
        self.arrive(window, cx);
    }

    /// A bot named as typed, on each server it can be made on, and the page that picks its face.
    fn new_bot_items(&self, cx: &App) -> Vec<Item> {
        let name = self.query_text(cx).trim().to_string();
        let servers = self.store.read(cx).bot_servers();
        let several = servers.len() > 1;
        let mut items: Vec<Item> = servers
            .iter()
            .map(|server| {
                let on = if several { format!(" on {}", server.short_name) } else { String::new() };
                let title = if name.is_empty() { "Name the Bot".to_string() } else { format!("Create {name}{on}") };
                let form = self.store.read(cx).remembered_new_bot(name.clone(), Some(server.id.clone()));
                let mut item = Item::new(
                    format!("create-bot-{}", server.id),
                    title,
                    "A face of its own, and its greeting once it is made",
                    ItemIcon::Symbol("bot-face"),
                    move |this, _, cx| {
                        let form = form.clone();
                        this.store.update(cx, |store, _| store.create_bot(Some(form)));
                    },
                );
                item.off = name.is_empty();
                item
            })
            .collect();
        items.push(Item::new(
            "choose-face",
            "Choose Face",
            "Its colour and shape, then its name",
            ItemIcon::Symbol("palette"),
            move |this, _, cx| {
                let name = name.clone();
                this.store.update(cx, |store, _| store.open_new_bot(name));
            },
        ));
        items
    }

    /// Finding in the open chat, and stopping its turn while one runs.
    fn chat_commands(store: &Store, stop_title: &str) -> Vec<Item> {
        let Some(chat) = store.changeable_thread() else { return Vec::new() };
        let find = Item::new("find", "Search in Chat", "", ItemIcon::Symbol("search"), |this, _, cx| {
            this.store.update(cx, |store, cx| store.open_find(None, None, cx))
        });
        let mut items = vec![find.keys(store.shortcuts.label("find.open"))];
        if chat.busy() {
            let stop = Item::new("stop", stop_title, "", ItemIcon::Symbol("circle-stop"), |this, _, cx| {
                this.store.update(cx, |store, cx| store.stop_thread(cx))
            });
            items.push(stop.keys(store.shortcuts.label("thread.stop")));
        }
        let asleep = chat.asleep.is_some();
        let sleep = Item::new(
            "sleep",
            if asleep { "Wake" } else { "Rest" },
            "",
            ItemIcon::Symbol(if asleep { "sun" } else { "moon" }),
            |this, _, cx| this.store.update(cx, |store, cx| store.toggle_archived(cx)),
        );
        items.push(sleep.keys(store.shortcuts.label("thread.done")));
        items
    }

    /// The tabs of the open chat's panel, each opened from here.
    fn tab_items(tabs: Vec<PanelTab>) -> Vec<Item> {
        tabs.into_iter()
            .map(|tab| {
                let (id, title, symbol) = (format!("tab-{}", tab.id()), tab.title(), tab.symbol());
                Item::new(id, title, "", ItemIcon::Symbol(symbol), move |this, _, cx| {
                    let tab = tab.clone();
                    this.store.update(cx, |store, _| store.open_tab(tab));
                })
            })
            .collect()
    }

    /// What can be done with the open bot: what its menu offers, its pages and its panel's tabs.
    fn bot_commands(&self, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        if store.right_panel.shown_agent.is_some() {
            return Vec::new();
        }
        let Some(bot) = store.selected_bot().filter(|bot| !bot.deleting) else { return Vec::new() };
        let (id, name) = (bot.bot.id.clone(), bot.bot.name.clone());
        let mut items = Self::chat_commands(store, "Stop the Agent");
        let (muted, mute_id) = (bot.bot.muted, id.clone());
        items.push(Item::new(
            "mute",
            if muted { "Unmute" } else { "Mute" },
            "",
            ItemIcon::Symbol(if muted { "bell" } else { "bell-off" }),
            move |this, _, cx| this.store.update(cx, |store, _| store.set_bot_muted(&mute_id, !muted)),
        ));
        let settings_id = id.clone();
        items.push(Item::new(
            "bot-settings",
            "Settings",
            format!("{name}'s face, instructions and agent"),
            ItemIcon::Symbol("sliders-horizontal"),
            move |this, _, cx| this.store.update(cx, |store, _| store.open_bot_settings(&settings_id)),
        ));
        for page in &bot.pages {
            let (bot_id, slug) = (id.clone(), page.page.slug.clone());
            items.push(Item::new(
                format!("page-{}", page.page.slug),
                format!("Open {}", page.page.title),
                page.updated_text.clone(),
                ItemIcon::Symbol("layout-dashboard"),
                move |this, _, cx| this.store.update(cx, |store, cx| store.open_page(&bot_id, &slug, cx)),
            ));
        }
        if let Some(open) = store.pages.open.as_ref().filter(|open| open.bot_id == id) {
            let title = open.page.as_ref().map(|page| page.page.title.clone()).unwrap_or_default();
            items.push(Item::new("close-page", "Close the Page", title, ItemIcon::Symbol("x"), |this, _, cx| {
                this.store.update(cx, |store, _| store.close_page())
            }));
        }
        items.extend(Self::tab_items(store.bot_tabs()));
        items.push(Item::new(
            "delete-bot",
            "Delete",
            format!("{name}, its chat, memory, home folder and agents"),
            ItemIcon::Symbol("trash-2"),
            move |this, _, cx| this.store.update(cx, |store, _| store.bots.deleting = Some(id.clone())),
        ));
        items
    }

    /// What can be done with the open group chat: what its menu offers, and its panel's tabs.
    fn group_commands(&self, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        if store.right_panel.shown_agent.is_some() {
            return Vec::new();
        }
        let Some(group) = store.selected_group() else { return Vec::new() };
        let (id, title) = (group.group.id.clone(), group.group.title.clone());
        let mut items = Self::chat_commands(store, "Stop the Agents");
        let (muted, mute_id) = (group.group.muted, id.clone());
        items.push(Item::new(
            "mute",
            if muted { "Unmute" } else { "Mute" },
            "",
            ItemIcon::Symbol(if muted { "bell" } else { "bell-off" }),
            move |this, _, cx| this.store.update(cx, |store, _| store.set_group_muted(&mute_id, !muted)),
        ));
        let settings_id = id.clone();
        items.push(Item::new(
            "group-settings",
            "Settings",
            format!("{title}'s title and members"),
            ItemIcon::Symbol("sliders-horizontal"),
            move |this, _, cx| this.store.update(cx, |store, _| store.open_group_settings(&settings_id)),
        ));
        items.extend(Self::tab_items(PanelTab::group()));
        items.push(Item::new(
            "delete-group",
            "Delete",
            format!("{title} and its chat"),
            ItemIcon::Symbol("trash-2"),
            move |this, _, cx| this.store.update(cx, |store, _| store.bots.deleting_group = Some(id.clone())),
        ));
        items
    }

    /// The servers that run an older version than the newest release. One whose agents work is
    /// updated once they finish, or now, with their threads going on after.
    fn server_updates(&self, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        let latest = store.updater.latest.clone().unwrap_or_default();
        let update = |id: String, title: String, detail: String, server: &Server, when: RestartWhen| {
            let server = server.clone();
            Item::new(id, title, detail, ItemIcon::Symbol("circle-arrow-down"), move |this, _, cx| {
                this.store.update(cx, |store, _| store.update_server(&server, when))
            })
        };
        store
            .live_servers()
            .filter(|server| store.is_outdated(server) && store.server_update(server).is_none())
            .flat_map(|server| {
                let detail = format!("From version {} to {latest}", server.version);
                let (id, name) = (format!("update-{}", server.id), &server.short_name);
                if !store.is_busy(server) || !server.can_choose_restart() {
                    return vec![update(id, format!("Update {name}"), detail, server, RestartWhen::Idle)];
                }
                vec![
                    update(id, format!("Update {name} When Agents Finish"), detail, server, RestartWhen::Idle),
                    update(
                        format!("update-now-{}", server.id),
                        format!("Update {name} Now"),
                        "Its agents stop and continue once it is back".into(),
                        server,
                        RestartWhen::Now,
                    ),
                ]
            })
            .collect()
    }

    fn commands(&self, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        let keys = |command: &str| store.shortcuts.label(command);
        let mut items = self.server_updates(cx);
        items.push(
            Item::new(
                "new-thread",
                "New Thread",
                "Choose a project to start in",
                ItemIcon::Symbol("square-pen"),
                |this, window, cx| this.open(PanelPage::Projects, window, cx),
            )
            .keeps_open()
            .keys(keys("chat.new")),
        );
        items.push(
            Item::new(
                "new-window",
                "New Window",
                "Another window, with a thread of its own",
                ItemIcon::Symbol("app-window"),
                |_, window, cx| window.dispatch_action(Box::new(crate::app_menu::Perform("window.new")), cx),
            )
            .keys(keys("window.new")),
        );
        items.push(
            Item::new(
                "new-bot",
                "New Bot",
                "A persistent assistant with routines and memory",
                ItemIcon::Symbol("bot-face"),
                |this, window, cx| this.name_bot(window, cx),
            )
            .keeps_open(),
        );
        // Offered wherever a bot can be made: the picker says when a server needs another bot first.
        if !store.bot_servers().is_empty() {
            items.push(Item::new(
                "new-group",
                "New Group Chat",
                "Two or more bots of a server, in one chat",
                ItemIcon::Symbol("bot-group"),
                |this, _, cx| this.store.update(cx, |store, _| store.open_new_group(Vec::new())),
            ));
        }
        items.push(
            Item::new(
                "go-to-thread",
                "Go To",
                go_to_detail(store),
                ItemIcon::Symbol("message-square-text"),
                |this, window, cx| this.open(PanelPage::Threads, window, cx),
            )
            .keeps_open()
            .keys(keys("threadPicker.toggle")),
        );
        if store.search_folder().is_some() {
            items.push(
                Item::new(
                    "go-to-file",
                    "Go to File",
                    "Open a file of this thread's folder",
                    ItemIcon::Symbol("file-search"),
                    |this, window, cx| this.open(PanelPage::Files, window, cx),
                )
                .keeps_open()
                .keys(keys("filePicker.toggle")),
            );
            items.push(
                Item::new(
                    "search-contents",
                    "Search Project Contents",
                    "Find text in this thread's files",
                    ItemIcon::Symbol("text-search"),
                    |this, window, cx| this.open(PanelPage::Contents, window, cx),
                )
                .keeps_open()
                .keys(keys("projectSearch.toggle")),
            );
        }
        items.push(self.add_project());
        items.push(Item::new(
            "add-server",
            "Add Server",
            "A machine that runs your agents",
            ItemIcon::Symbol("server"),
            |this, _, cx| this.store.update(cx, |store, _| store.shows_add_server = true),
        ));
        items.push(Item::new(
            "check-updates",
            "Check for Updates",
            format!("Motile {}", store.updater.current),
            ItemIcon::Symbol("refresh-cw"),
            |this, _, cx| this.store.update(cx, |store, cx| store.updater.check(true, cx)),
        ));
        items.push(
            Item::new(
                "appearance",
                "Appearance",
                "System, light or dark",
                ItemIcon::Symbol("sun-moon"),
                |this, window, cx| this.open(PanelPage::Appearance, window, cx),
            )
            .keeps_open()
            .keys(keys("appearance.choose")),
        );
        items.push(
            Item::new(
                "settings",
                "Settings",
                "Appearance, servers and projects",
                ItemIcon::Symbol("settings"),
                |_, window, cx| window.dispatch_action(Box::new(crate::app_menu::Perform("settings.open")), cx),
            )
            .keys(keys("settings.open")),
        );
        items.push(Item::new(
            "shortcuts",
            "Keybindings",
            "Change the keys of every command",
            ItemIcon::Symbol("keyboard"),
            |this, _, cx| this.store.update(cx, |store, _| store.open_settings(SettingsSection::Keyboard, None)),
        ));
        items.push(
            Item::new(
                "usage",
                "Usage",
                "Activity, cost, tokens and limits",
                ItemIcon::Symbol("chart-column"),
                |_, window, cx| window.dispatch_action(Box::new(crate::app_menu::Perform("usage.open")), cx),
            )
            .keys(keys("usage.open")),
        );
        items
    }

    // Acting

    fn open(&mut self, page: PanelPage, window: &mut Window, cx: &mut Context<Self>) {
        self.pages.push(page);
        self.arrive(window, cx);
    }

    fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pages.len() < 2 {
            return;
        }
        self.naming_bot = false;
        self.pages.pop();
        self.arrive(window, cx);
    }

    /// Moves between the repositories and what GitHub still needs as the server's answer changes.
    fn follow_github(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let github = &self.store.read(cx).github;
        let replacement = match self.page() {
            PanelPage::Github(id) if github.get(&id) != Some(&GitHubState::Ready) => PanelPage::GithubSetup(id),
            PanelPage::GithubSetup(id) if github.get(&id) == Some(&GitHubState::Ready) => PanelPage::Github(id),
            _ => return,
        };
        if let Some(last) = self.pages.last_mut() {
            *last = replacement;
        }
        self.arrive(window, cx);
    }

    fn arrive(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.copied = false;
        self.listing = None;
        self.images = None;
        self.paths = None;
        self.contents = None;
        self.options = ContentOptions::default();
        self.browse_error = None;
        self.ranking = None;
        self.earlier_ranking = self.store.read(cx).panel_ranking.clone();
        self.ranked_signature = 0;
        let shown = (!self.naming_bot).then(|| self.page());
        if self.store.read(cx).panel_shown != shown {
            self.store.update(cx, |store, _| store.panel_shown = shown);
        }
        let query = match self.page() {
            PanelPage::Folder(_) => "~/".into(),
            _ => String::new(),
        };
        self.set_query(query, window, cx);
        let prompt = self.prompt(cx);
        self.query.update(cx, |query, cx| query.set_placeholder(prompt, window, cx));
        let lists_repos = match self.page() {
            PanelPage::Github(id) => Some(id),
            PanelPage::Sources(id) if self.store.read(cx).github.get(&id) == Some(&GitHubState::Ready) => Some(id),
            _ => None,
        };
        if let Some(id) = lists_repos {
            self.store.update(cx, |store, _| store.load_repos(&id, false));
        }
        self.refresh(cx);
    }

    /// Asks for the folders under the typed path, or the images that fit the search. Placeholders
    /// take the place of what is shown when the answer takes a while.
    fn browse(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        let page = self.page();
        if !matches!(page, PanelPage::Folder(_) | PanelPage::Icon(_) | PanelPage::Files | PanelPage::Contents) {
            return;
        }
        self.browses_asked += 1;
        let asked = self.browses_asked;
        let query = self.query_text(cx);
        let panel = cx.entity().downgrade();
        let folder = self.store.read(cx).search_folder();
        // The core waits for the typing to stop before it asks the server for the files.
        let mut placeholders_after = Duration::from_millis(150);
        match page {
            PanelPage::Files | PanelPage::Contents if folder.is_none() => return,
            PanelPage::Contents if query.trim().is_empty() => {
                self.browses_answered = asked;
                self.contents = None;
                self.browse_error = None;
                return self.refresh(cx);
            }
            PanelPage::Files => {
                placeholders_after = Duration::from_millis(400);
                let Some(folder) = folder else { return };
                self.store.update(cx, |store, _| {
                    store.search_paths(
                        &folder,
                        query,
                        Box::new(move |_, result, cx| {
                            let _ = panel.update(cx, |this, cx| {
                                this.answered(asked, result.map(Rc::new), |this, found| this.paths = found, cx)
                            });
                        }),
                    );
                });
            }
            PanelPage::Contents => {
                placeholders_after = Duration::from_millis(400);
                let Some(folder) = folder else { return };
                let options = self.options;
                self.store.update(cx, |store, _| {
                    store.search_contents(
                        &folder,
                        query,
                        options,
                        Box::new(move |_, result, cx| {
                            let _ = panel.update(cx, |this, cx| {
                                this.answered(asked, result.map(Rc::new), |this, found| this.contents = found, cx)
                            });
                        }),
                    );
                });
            }
            PanelPage::Folder(id) => self.store.update(cx, |store, _| {
                store.browse(&id, query, move |_, result, cx| {
                    let _ = panel
                        .update(cx, |this, cx| this.answered(asked, result, |this, found| this.listing = found, cx));
                });
            }),
            PanelPage::Icon(id) => {
                let Some(project) = self.store.read(cx).project(Some(&id)).cloned() else { return };
                self.store.update(cx, |store, _| {
                    store.project_images(&project, query, move |_, result, cx| {
                        let _ = panel
                            .update(cx, |this, cx| this.answered(asked, result, |this, found| this.images = found, cx));
                    });
                });
            }
            _ => return,
        }
        cx.spawn(async move |this, cx| {
            cx.background_executor().timer(placeholders_after).await;
            let _ = this.update(cx, |this, cx| {
                if asked == this.browses_asked && this.browses_answered < asked {
                    this.listing = None;
                    this.images = None;
                    this.paths = None;
                    this.contents = None;
                    this.browse_error = None;
                    this.refresh(cx);
                }
            });
        })
        .detach();
    }

    /// Keeps what the server answered, unless something was asked for since.
    fn answered<Found>(
        &mut self,
        asked: u64,
        result: Result<Found, String>,
        keep: impl FnOnce(&mut Self, Option<Found>),
        cx: &mut Context<Self>,
    ) {
        if asked != self.browses_asked {
            return;
        }
        self.browses_answered = asked;
        match result {
            Ok(found) => {
                keep(self, Some(found));
                self.browse_error = None;
            }
            Err(error) => {
                keep(self, None);
                self.browse_error = Some(error);
            }
        }
        self.refresh(cx);
    }

    fn run(&mut self, item: &Item, window: &mut Window, cx: &mut Context<Self>) {
        if !item.selectable() {
            return;
        }
        let query = self.query_text(cx);
        if self.ranks() && !query.trim().is_empty() {
            let id = item.pick.clone();
            self.store.update(cx, |store, _| store.send(Command::PanelPicked { query, id }));
        }
        if !item.keeps_open {
            self.close(cx);
        }
        (item.action)(self, window, cx);
        self.store.update(cx, |_, cx| cx.notify());
    }

    fn run_highlighted(&mut self, alternate: bool, window: &mut Window, cx: &mut Context<Self>) {
        let sections = self.current(cx);
        let Some(item) =
            sections.iter().flat_map(|section| &section.items).find(|item| item.index == Some(self.highlighted))
        else {
            return;
        };
        match item.alternate.clone().filter(|_| alternate) {
            Some(alternate) => {
                self.close(cx);
                alternate(self, window, cx);
            }
            None => self.run(item, window, cx),
        }
    }

    fn move_highlight(&mut self, step: isize, cx: &mut Context<Self>) {
        let sections = self.current(cx);
        let count = sections.iter().flat_map(|section| &section.items).filter(|item| item.selectable()).count();
        if count == 0 {
            return;
        }
        self.highlighted = (self.highlighted as isize + step).clamp(0, count as isize - 1) as usize;
        let highlighted = self.highlighted;
        let entry = self.entries.iter().position(|entry| {
            matches!(entry, Entry::Row(section, item) if sections[*section].items[*item].index == Some(highlighted))
        });
        if let Some(entry) = entry {
            self.list.scroll_to_reveal_item(entry);
        }
        cx.notify();
    }

    /// Goes into the highlighted folder, as Return does, but never adds one.
    fn complete_folder(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let sections = self.current(cx);
        let highlighted = sections
            .iter()
            .flat_map(|section| &section.items)
            .find(|item| item.index == Some(self.highlighted) && item.keeps_open);
        if let Some(item) = highlighted {
            self.run(item, window, cx);
        }
    }

    /// Switches one of the ways the contents are searched, and searches again.
    fn toggle_option(&mut self, toggle: fn(&mut ContentOptions), window: &mut Window, cx: &mut Context<Self>) {
        toggle(&mut self.options);
        self.browse(window, cx);
        self.refresh(cx);
    }

    /// Lists the repositories again, to find one made since.
    fn refresh_repos(&mut self, cx: &mut Context<Self>) {
        let PanelPage::Github(id) = self.page() else { return };
        self.store.update(cx, |store, cx| {
            store.load_repos(&id, true);
            cx.notify();
        });
    }

    /// Takes the keys the panel is steered with before the search field does.
    fn key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let command = event.keystroke.modifiers.secondary();
        let handled = match event.keystroke.key.as_str() {
            "escape" if self.pages.len() > 1 => {
                self.back(window, cx);
                true
            }
            "escape" => {
                self.close(cx);
                true
            }
            "tab" if matches!(self.page(), PanelPage::Folder(_)) => {
                self.complete_folder(window, cx);
                true
            }
            "down" => {
                self.move_highlight(1, cx);
                true
            }
            "up" => {
                self.move_highlight(-1, cx);
                true
            }
            "enter" => {
                self.run_highlighted(command, window, cx);
                true
            }
            "backspace" if self.query_text(cx).is_empty() && self.pages.len() > 1 => {
                self.back(window, cx);
                true
            }
            "r" if command => {
                if !matches!(self.page(), PanelPage::Github(_)) {
                    return;
                }
                self.refresh_repos(cx);
                true
            }
            digit if command => {
                let Some(digit) = digit.parse::<usize>().ok().filter(|digit| (1..=9).contains(digit)) else { return };
                let sections = self.current(cx);
                let mut items = sections.iter().flat_map(|section| &section.items);
                // The projects' page labels its projects with their digits; elsewhere a digit is a row's place.
                let labelled = items.clone().find(|item| item.shortcut == Some(digit));
                let Some(item) = labelled.or_else(|| items.find(|item| item.index == Some(digit - 1))) else {
                    return;
                };
                self.run(item, window, cx);
                true
            }
            _ => false,
        };
        if handled {
            cx.stop_propagation();
        }
    }

    // Parts

    fn prompt(&self, cx: &App) -> String {
        if self.naming_bot {
            return "Bot name".into();
        }
        match self.page() {
            PanelPage::Commands => "Search chats, projects and commands".into(),
            PanelPage::Projects => "Start a thread in".into(),
            PanelPage::DraftProject => "Search projects".into(),
            PanelPage::Threads => "Go to thread".into(),
            PanelPage::Servers => "Add a project on".into(),
            PanelPage::Sources(_) => "Add a project".into(),
            PanelPage::NewProject(_) => "Project name".into(),
            PanelPage::Github(_) => "Search your repositories".into(),
            PanelPage::GithubSetup(_) => "Set up GitHub".into(),
            PanelPage::Folder(id) => format!("Path on {}", self.server_name(&id, cx)),
            PanelPage::Icon(id) => {
                let name = self.store.read(cx).project(Some(&id)).map(|project| project.name.clone());
                format!("Search the images in {}", name.unwrap_or("the project".into()))
            }
            PanelPage::Files => "Search files by name".into(),
            PanelPage::Contents => "Search in files".into(),
            PanelPage::Appearance => "Choose an appearance".into(),
            PanelPage::Snooze(_) => "Try 4 pm, 2 days or Feb 9".into(),
        }
    }

    fn empty_text(&self, cx: &App) -> String {
        match self.page() {
            PanelPage::Folder(_) => self.browse_error.clone().unwrap_or("No folders found".into()),
            PanelPage::Icon(_) => self.browse_error.clone().unwrap_or("No images found".into()),
            PanelPage::Github(id) => {
                self.store.read(cx).repo_errors.get(&id).cloned().unwrap_or("No repository found".into())
            }
            PanelPage::Files | PanelPage::Contents if self.store.read(cx).search_folder().is_none() => NO_FOLDER.into(),
            PanelPage::Files if self.query_text(cx).trim().is_empty() => {
                self.browse_error.clone().unwrap_or("No files found.".into())
            }
            PanelPage::Files => self.browse_error.clone().unwrap_or("No matching files.".into()),
            PanelPage::Contents if self.query_text(cx).trim().is_empty() => {
                "Type to search across your project.".into()
            }
            PanelPage::Contents => self.browse_error.clone().unwrap_or("No results found.".into()),
            _ if self.ranks() && self.ranking.is_none() => String::new(),
            PanelPage::Commands if self.query_text(cx).trim_start().starts_with('>') => "No matching commands.".into(),
            PanelPage::Commands if !self.naming_bot => "No matching commands, projects or threads.".into(),
            _ => "Nothing found".into(),
        }
    }

    /// What a server refused, or why it couldn't list the repositories again.
    fn notice(&self, cx: &App) -> Option<String> {
        let store = self.store.read(cx);
        let PanelPage::Github(id) = self.page() else { return store.panel_notice.clone() };
        if !store.repos.contains_key(&id) {
            return store.panel_notice.clone();
        }
        store.panel_notice.clone().or_else(|| store.repo_errors.get(&id).cloned())
    }

    /// The pages that fill as the server answers keep one height, so nothing moves when it does.
    fn height(&self, sections: &[Section], notice: bool) -> f32 {
        let fills = matches!(
            self.page(),
            PanelPage::Github(_) | PanelPage::Folder(_) | PanelPage::Icon(_) | PanelPage::Files | PanelPage::Contents
        );
        if fills {
            return MAX_HEIGHT;
        }
        let notice = if notice { NOTICE_HEIGHT } else { 0. };
        let rows: f32 = sections.iter().flat_map(|section| &section.items).map(Item::height).sum();
        (rows + sections.len() as f32 * SECTION_HEIGHT + 10. + notice).clamp(MIN_HEIGHT, MAX_HEIGHT)
    }

    fn header(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let leading: AnyElement = if self.pages.len() > 1 {
            ActionButton::icon("panel-back", "arrow-left", "Back")
                .surface(SURFACE)
                .on_click(cx.listener(|this, _, window, cx| this.back(window, cx)))
                .into_any_element()
        } else {
            div()
                .size(px(ControlSize::Regular.height()))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .child(icons::symbol("search", IconSize::Lg).text_color(c.muted_stronger_foreground))
                .into_any_element()
        };
        let field_size = ControlSize::Large;
        let refresh_help = format!("Refresh ({})", self.store.read(cx).shortcuts.keys_label("mod+r"));
        let refresh = match self.page() {
            PanelPage::Github(id) => Some(self.store.read(cx).repo_listing.listing.contains(&id)),
            _ => None,
        };
        let searches_files = matches!(self.page(), PanelPage::Files | PanelPage::Contents);
        let disabled = searches_files && self.store.read(cx).search_folder().is_none();
        let options = (self.page() == PanelPage::Contents).then_some(self.options);
        div()
            .h(px(52.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(10.))
            .child(leading)
            .child(
                div().flex_1().min_w_0().h_full().mx(px(-(field_size.padding() - 2.))).child(
                    InputField::new(&self.query)
                        .variant(InputVariant::Bare)
                        .size(field_size)
                        .text_size(TextSize::Lg)
                        .surface(SURFACE)
                        .disabled(disabled),
                ),
            )
            .when_some(options, |header, options| {
                let toggles = OptionToggle::ALL;
                header.child(div().flex().items_center().children(toggles.into_iter().enumerate().map(
                    |(index, toggle)| {
                        let flip = toggle.flip;
                        ActionButton::icon(toggle.id, toggle.symbol, toggle.help)
                            .surface(SURFACE)
                            .selected((toggle.on)(&options))
                            .disabled(disabled)
                            .margin(crate::ui::sharing(TOGGLE_GAP, index, toggles.len()))
                            .on_click(cx.listener(move |this, _, window, cx| this.toggle_option(flip, window, cx)))
                    },
                )))
            })
            .when_some(refresh, |header, listing| {
                header.child(
                    ActionButton::icon("refresh-repos", "rotate-cw", refresh_help)
                        .surface(SURFACE)
                        .pending(listing)
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_repos(cx))),
                )
            })
    }

    /// The list's rows: the sections' titles and items, what is said when nothing was found, and
    /// what a server refused. The list starts over at the top when they change.
    fn follow_entries(&mut self, sections: &[Section], notice: Option<String>, height: f32, cx: &App) {
        let mut entries = Vec::new();
        let empty = sections.iter().all(|section| section.items.is_empty());
        if empty {
            let notice = if notice.is_some() { NOTICE_HEIGHT } else { 0. };
            entries.push(Entry::Empty(self.empty_text(cx), height - notice));
        }
        for (position, section) in sections.iter().enumerate() {
            if !section.title.is_empty() {
                entries.push(Entry::Title(position));
            }
            if section.file.is_some() {
                entries.push(Entry::Heading(position));
            }
            entries.extend((0..section.items.len()).map(|item| Entry::Row(position, item)));
        }
        entries.extend(notice.map(Entry::Notice));
        if !empty {
            entries.push(Entry::End);
        }
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        for entry in &entries {
            match entry {
                Entry::Row(section, item) => sections[*section].items[*item].id.hash(&mut hasher),
                Entry::Title(section) => sections[*section].title.hash(&mut hasher),
                Entry::Heading(section) => sections[*section].file.as_ref().map(|file| &file.path).hash(&mut hasher),
                Entry::Empty(text, height) => (text, height.to_bits()).hash(&mut hasher),
                Entry::Notice(text) => text.hash(&mut hasher),
                Entry::End => {}
            }
        }
        let signature = hasher.finish();
        if signature != self.entries_signature || entries.len() != self.list.item_count() {
            self.entries_signature = signature;
            self.list.reset(entries.len());
        }
        self.entries = Rc::new(entries);
    }

    fn entry(&self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let Some(entry) = self.entries.get(index) else { return div().into_any_element() };
        match entry {
            Entry::Empty(text, height) => div()
                .w_full()
                .h(px(*height))
                .px(px(24.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(TextSize::Sm)
                .text_color(c.muted_stronger_foreground)
                .text_center()
                .child(text.clone())
                .into_any_element(),
            Entry::Heading(section) => self.file_heading(*section, cx),
            Entry::Title(section) => div()
                .px(px(SIDE_MARGIN + 10.))
                .pt(px(10.))
                .pb(px(4.))
                .text_size(TextSize::Xs)
                .font_weight(FontWeight::MEDIUM)
                .text_color(c.muted_stronger_foreground)
                .child(self.shown[*section].title.clone())
                .into_any_element(),
            Entry::Row(section, item) => {
                let shown = self.shown.clone();
                self.row(&shown[*section].items[*item], cx)
            }
            Entry::Notice(notice) => div()
                .h(px(NOTICE_HEIGHT))
                .px(px(SIDE_MARGIN + 10.))
                .flex()
                .items_center()
                .text_size(TextSize::Xs)
                .text_color(c.destructive)
                .line_clamp(2)
                .child(notice.clone())
                .into_any_element(),
            Entry::End => div().h(px(8.)).into_any_element(),
        }
    }

    /// The file the lines under it were found in: its icon, its name, its folder and how many
    /// matches it has.
    fn file_heading(&self, section: usize, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let Some(file) = &self.shown[section].file else { return div().into_any_element() };
        div()
            .w_full()
            .h(px(FILE_HEADING_HEIGHT))
            .px(px(SIDE_MARGIN + 10.))
            .pt(px(6.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(icons::symbol(file_symbol(&file.path), IconSize::Md).text_color(c.muted_foreground))
            .child(
                div().flex_shrink_0().text_size(TextSize::Sm).font_weight(FontWeight::MEDIUM).child(file.name.clone()),
            )
            .child(
                crate::ui::middle_truncated(file.folder.clone())
                    .min_w_0()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_stronger_foreground),
            )
            .child(div().flex_1())
            .child(
                div()
                    .flex_shrink_0()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_stronger_foreground)
                    .child(file.count.to_string()),
            )
            .into_any_element()
    }

    fn row(&self, item: &Item, cx: &mut Context<Self>) -> AnyElement {
        let c = colors(cx);
        let placeholder_fill = c.muted_strongest_plus_foreground;
        let lit = item.selectable() && item.index == Some(self.highlighted);
        let placeholder = item.placeholder_lines > 0;
        let icon: AnyElement = match &item.icon {
            ItemIcon::Symbol(_) if placeholder => {
                div().size(px(ROW_ICON.side())).rounded(px(Radius::XS)).bg(placeholder_fill).into_any_element()
            }
            ItemIcon::Symbol(name) => icons::symbol(name, ROW_ICON).text_color(c.muted_foreground).into_any_element(),
            ItemIcon::GitHub => logos::github_mark(ROW_ICON, cx).text_color(c.muted_foreground).into_any_element(),
            ItemIcon::Project(project) => logos::project_icon(project.as_ref().as_ref(), ROW_ICON, cx),
            ItemIcon::Face(drawing, color) => {
                bot_face(drawing, face_color(color, cx), ROW_ICON.side()).into_any_element()
            }
            ItemIcon::Faces(faces) => {
                let faces: Vec<(FaceDrawing, Hsla)> =
                    faces.iter().map(|(drawing, color)| (drawing.clone(), face_color(color, cx))).collect();
                let backdrop =
                    if lit { SURFACE.color(c).blend(SURFACE.layer(Layer::Row, c)) } else { SURFACE.color(c) };
                group_faces(&faces, ROW_ICON.side(), backdrop).into_any_element()
            }
            ItemIcon::Image(image) => {
                let (image, project) = image.as_ref();
                match self.store.update(cx, |store, _| store.project_image_file(project, image)) {
                    Some(file) => logos::icon_file(file, ROW_ICON, "image", cx),
                    None => icons::symbol("image", ROW_ICON).text_color(c.muted_foreground).into_any_element(),
                }
            }
        };
        let paths = self.page() == PanelPage::Files;
        let text = match &item.code {
            _ if placeholder => placeholder_lines(item, placeholder_fill),
            Some(line) => code_line(line, c),
            None => lines(item, paths, c),
        };
        let trailing: Option<AnyElement> = if item.busy {
            Some(div().text_color(c.muted_foreground).child(Spinner::regular().render(cx)).into_any_element())
        } else if let Some(note) = &item.note {
            Some(
                div()
                    .text_size(TextSize::Xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if item.warns { c.warning } else { c.muted_stronger_foreground })
                    .when(item.warns, |note| note.px(px(8.)).py(px(3.)).rounded_full().bg(c.wash(c.warning, false)))
                    .child(note.clone())
                    .into_any_element(),
            )
        } else {
            let shortcuts = &self.store.read(cx).shortcuts;
            let digit = |digit: usize| shortcuts.keys_label(&format!("mod+{digit}"));
            item.keys.clone().or_else(|| item.shortcut.map(digit)).map(|keys| {
                div()
                    .text_size(TextSize::Xs)
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(c.muted_stronger_foreground)
                    .child(keys)
                    .into_any_element()
            })
        };
        let index = item.index;
        let selectable = item.selectable();
        let id = item.id.clone();
        let row_light = SURFACE.layer(Layer::Row, c);
        // Every row lights under the pointer, as a button does, though only some can be run.
        let row = div()
            .id(SharedString::from(format!("panel-{}", item.id)))
            .group("panel-row")
            .px(px(SIDE_MARGIN))
            .child(
                div()
                    .h(px(item.height()))
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .rounded(px(ROW_RADIUS))
                    .when(lit, |row| row.bg(row_light))
                    .when(!lit, |row| row.group_hover("panel-row", move |row| row.bg(row_light)))
                    .when(item.off, |row| row.opacity(c.opacity(Opacity::Disabled)))
                    .when(item.code.is_none(), |row| {
                        row.child(
                            div()
                                .size(px(ROW_ICON.side()))
                                .flex_shrink_0()
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(icon),
                        )
                    })
                    .child(div().flex_1().min_w_0().flex().child(text))
                    .children(trailing.map(|trailing| div().ml(px(8.)).flex_shrink_0().child(trailing))),
            )
            .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                if let (true, Some(index)) = (*hovered, index)
                    && this.highlighted != index
                {
                    this.highlighted = index;
                    cx.notify();
                }
            }))
            .when(selectable, |row| {
                row.on_click(cx.listener(move |this, _, window, cx| {
                    let sections = this.current(cx);
                    if let Some(item) = sections.iter().flat_map(|section| &section.items).find(|item| item.id == id) {
                        this.run(item, window, cx);
                    }
                }))
            });
        if placeholder {
            let faded = c.opacity(Opacity::Disabled);
            return row
                .with_animation(
                    SharedString::from(format!("placeholder-{}", item.id)),
                    Animation::new(Duration::from_millis(1600)).repeat(),
                    move |row, delta| row.opacity(1. - (1. - faded) * (1. - (delta * 2. - 1.).abs())),
                )
                .into_any_element();
        }
        row.into_any_element()
    }

    fn hints(&self, cx: &App) -> impl IntoElement {
        let c = colors(cx);
        let shortcuts = &self.store.read(cx).shortcuts;
        // Each of `keys` as `keybindings.json` writes it, its caps drawn for the system.
        let hint = |keys: &[&str], text: &str| {
            let caps: Vec<String> = keys.iter().flat_map(|keys| shortcuts.caps_of(keys)).collect();
            div()
                .flex()
                .items_center()
                .gap(px(5.))
                .text_color(c.muted_foreground)
                .child(KeyCaps::new(caps))
                .child(div().text_size(TextSize::Xs).child(text.to_string()))
        };
        let folder = matches!(self.page(), PanelPage::Folder(_));
        let opens = matches!(self.page(), PanelPage::Files | PanelPage::Contents);
        let github = matches!(self.page(), PanelPage::Github(_));
        let back = self.pages.len() > 1;
        div()
            .h(px(40.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(14.))
            .child(hint(&["up", "down"], "Navigate"))
            .when(folder, |hints| hints.child(hint(&["enter"], "Open")).child(hint(&["mod+enter"], "Add")))
            .when(opens, |hints| hints.child(hint(&["enter"], "Open")))
            .when(!folder && !opens, |hints| hints.child(hint(&["enter"], "Select")))
            .when(github, |hints| hints.child(hint(&["mod+r"], "Refresh")))
            .child(hint(&["escape"], if back { "Back" } else { "Close" }))
            .child(div().flex_1())
            .children(self.status(cx))
    }

    /// What the footer says at its end: that servers still search the messages, or how the search
    /// through the files went.
    fn status(&self, cx: &App) -> Option<Div> {
        let c = colors(cx);
        let query = self.query_text(cx);
        let waiting = |text: &str| {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .text_size(TextSize::Xs)
                .text_color(c.muted_stronger_foreground)
                .child(Spinner::new(IconSize::Sm).render(cx))
                .child(text.to_string())
        };
        let said = |text: String, color: Hsla| div().text_size(TextSize::Xs).text_color(color).child(text);
        if query.trim().is_empty() {
            return None;
        }
        if self.ranks() {
            return self.ranking.as_ref().filter(|ranking| ranking.searching).map(|_| waiting("Searching messages"));
        }
        if self.page() != PanelPage::Contents || self.store.read(cx).search_folder().is_none() {
            return None;
        }
        if self.browses_answered < self.browses_asked {
            return Some(waiting("Searching"));
        }
        let contents = self.contents.as_ref()?;
        if contents.invalid_regex {
            return Some(said("Invalid regular expression".into(), c.destructive));
        }
        (contents.matches > 0).then(|| said(contents.summary(), c.muted_stronger_foreground))
    }
}

/// The title and the detail, or the detail's parts between dots, or what the search found, which
/// gives up its middle when it is a path.
fn lines(item: &Item, paths: bool, c: &Colors) -> Div {
    let title = div()
        .h(px(TITLE_HEIGHT))
        .text_size(TextSize::Md)
        .line_height(px(TITLE_HEIGHT))
        .truncate()
        .child(marked(&item.title, "", &item.title_parts, None, c));
    if item.one_line {
        return div().flex().items_center().gap(px(DOT_GAP)).min_w_0().child(title.flex_shrink_0()).when(
            !item.detail_parts.is_empty(),
            |line| {
                line.child(div().text_size(TextSize::Xs).text_color(c.muted_stronger_foreground).child("·"))
                    .child(detail_parts(&item.detail_parts, c).min_w_0())
            },
        );
    }
    if let Some((before, parts)) = &item.found {
        let found = div()
            .min_w_0()
            .whitespace_nowrap()
            .overflow_hidden()
            .map(|found| if paths { found.text_ellipsis_middle() } else { found.text_ellipsis() })
            .h(px(DETAIL_HEIGHT))
            .text_size(TextSize::Xs)
            .line_height(px(DETAIL_HEIGHT))
            .text_color(c.muted_foreground)
            .child(marked("", before, parts, Some(c.muted_foreground), c));
        return div().flex().flex_col().gap(px(2.)).min_w_0().child(title).child(found);
    }
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .min_w_0()
        .child(title)
        .when(!item.detail_parts.is_empty(), |text| text.child(detail_parts(&item.detail_parts, c)))
        .when(item.detail_parts.is_empty() && !item.detail.is_empty(), |text| {
            text.child(
                crate::ui::middle_truncated(item.detail.clone())
                    .h(px(DETAIL_HEIGHT))
                    .text_size(TextSize::Xs)
                    .line_height(px(DETAIL_HEIGHT))
                    .text_color(c.muted_foreground),
            )
        })
}

/// `before`, then the parts with what the search found set off as the sidebar's search results
/// set it off; `text` alone when there are no parts. `muted` is the colour of what wasn't found,
/// when it isn't the text's own.
fn marked(text: &str, before: &str, parts: &[Part], muted: Option<Hsla>, c: &Colors) -> StyledText {
    if parts.is_empty() {
        return StyledText::new(format!("{before}{text}"));
    }
    let mut shown = before.to_string();
    let mut runs = Vec::new();
    if !before.is_empty() {
        let style = HighlightStyle { font_weight: Some(FontWeight::MEDIUM), ..Default::default() };
        runs.push((0..shown.len(), style));
    }
    for part in parts {
        let start = shown.len();
        shown.push_str(&part.text);
        let style = if part.matched {
            HighlightStyle { color: Some(c.foreground), font_weight: Some(FontWeight::SEMIBOLD), ..Default::default() }
        } else {
            HighlightStyle { color: muted, ..Default::default() }
        };
        runs.push((start..shown.len(), style));
    }
    StyledText::new(shown).with_highlights(runs)
}

/// A line found in a file: its number, then the line as code, its matches lit.
fn code_line(line: &FoundLine, c: &Colors) -> Div {
    let (text, runs) = crate::panel::code_view::found_line(&line.text, &line.spans, &line.matches, c);
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_center()
        .gap(px(12.))
        .child(
            div()
                .w(px(LINE_NUMBER_WIDTH))
                .flex_shrink_0()
                .flex()
                .justify_end()
                .text_size(crate::theme::CODE_SIZE)
                .font_family(crate::theme::mono_font())
                .text_color(c.muted_stronger_foreground)
                .child(line.line.to_string()),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(crate::theme::CODE_SIZE)
                .child(StyledText::new(text).with_runs(runs)),
        )
}

fn detail_parts(parts: &[String], c: &Colors) -> Div {
    let mut row = div()
        .h(px(DETAIL_HEIGHT))
        .flex()
        .items_center()
        .gap(px(DOT_GAP))
        .text_size(TextSize::Xs)
        .line_height(px(DETAIL_HEIGHT))
        .text_color(c.muted_foreground);
    for (position, text) in parts.iter().enumerate() {
        if position > 0 {
            row = row.child(div().text_color(c.muted_stronger_foreground).child("·"));
        }
        row = row.child(
            crate::ui::middle_truncated(text.clone()).min_w_0().when(position == 0, |part| part.flex_shrink_0()),
        );
    }
    row
}

/// Bars where the text will be, each in the room its line takes.
fn placeholder_lines(item: &Item, fill: Hsla) -> Div {
    const TITLES: [f32; 8] = [150., 210., 120., 180., 240., 140., 200., 160.];
    const DETAILS: [f32; 8] = [280., 190., 320., 230., 150., 300., 210., 260.];
    let position = item.index.unwrap_or(0) % 8;
    let bar = |width: f32, height: f32, room: f32| {
        div()
            .h(px(room))
            .flex()
            .items_center()
            .child(div().w(px(width)).h(px(height)).rounded(px(height / 2.)).bg(fill))
    };
    div()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(bar(TITLES[position], 10., TITLE_HEIGHT))
        .when(item.placeholder_lines > 1, |text| text.child(bar(DETAILS[position], 8., DETAIL_HEIGHT)))
}

/// The repositories that answer the search, the best first and the last pushed among equals.
fn found<'a>(repos: &'a [Repo], search: &str) -> Vec<&'a Repo> {
    if search.is_empty() {
        return repos.iter().collect();
    }
    let mut ranked: Vec<(u8, usize, &Repo)> =
        repos.iter().enumerate().filter_map(|(position, repo)| Some((rank(repo, search)?, position, repo))).collect();
    ranked.sort_by_key(|(rank, position, _)| (*rank, *position));
    ranked.into_iter().map(|(_, _, repo)| repo).collect()
}

/// How well a repository answers a lowercased search, the best at 0: the name after the owner
/// starting with it, then the whole name, then the name holding it, then the description.
fn rank(repo: &Repo, search: &str) -> Option<u8> {
    let name = repo.name.to_lowercase();
    let short = name.split_once('/').map_or(name.as_str(), |(_, short)| short);
    if short.starts_with(search) {
        return Some(0);
    }
    if name.starts_with(search) {
        return Some(1);
    }
    if name.contains(search) {
        return Some(2);
    }
    let description = repo.description.as_deref().unwrap_or_default().to_lowercase();
    description.contains(search).then_some(3)
}

/// An `owner/name` that GitHub could have.
fn is_repo_name(text: &str) -> bool {
    let allowed = |part: &str| !part.is_empty() && part.chars().all(|ch| ch.is_alphanumeric() || "_.-".contains(ch));
    matches!(text.split_once('/'), Some((owner, name)) if allowed(owner) && allowed(name))
}

/// A thread as Go To lists it: its project, the thread an agent started it from, and what it is
/// up to.
fn thread_item(store: &Store, thread: &ThreadInfo) -> Item {
    let project = store.project(Some(&thread.project_id)).cloned();
    let name = project.as_ref().map_or_else(|| last_component(&thread.cwd), |project| project.name.clone());
    let from = thread
        .started_from()
        .and_then(|id| store.threads.get(id))
        .map(|parent| format!(" · From {}", parent.title))
        .unwrap_or_default();
    let state = if thread.is_archived() {
        "Archived".to_string()
    } else if thread.section == motile_core::api::Section::Snoozed {
        "Snoozed".to_string()
    } else if thread.out_of_reach && thread.unfinished() {
        "Off".to_string()
    } else if let Some(waits) = thread.waits_for() {
        capitalized(waiting_phrase(waits))
    } else if thread.is_under_way() {
        "Moving".into()
    } else if thread.working() {
        "Working".into()
    } else if thread.monitoring {
        "Monitoring".into()
    } else if let Some(interruption) = thread.interruption {
        interruption_label(interruption).0.to_string()
    } else {
        capitalized(&ago(thread.updated_at))
    };
    let id = thread.id.clone();
    Item::new(
        format!("thread-{}", thread.id),
        thread.title.clone(),
        format!("{name}{from} · {state}"),
        ItemIcon::Project(Box::new(project)),
        move |this, _, cx| {
            let id = id.clone();
            this.store.update(cx, |store, cx| store.reveal_thread(id, cx));
        },
    )
}

/// A bot with what it said last.
fn bot_item(store: &Store, bot: &BotView) -> Item {
    let said = if bot.preview.is_empty() { "Bot".to_string() } else { bot.preview.clone() };
    let state = chat_state(store, &bot.bot.chat_id, bot.needs_you, bot.last_at);
    let chat_id = bot.bot.chat_id.clone();
    let mut item = Item::new(
        format!("bot-{}", bot.bot.id),
        bot.bot.name.clone(),
        format!("{said} · {state}"),
        ItemIcon::Face(Box::new(bot.drawing.clone()), bot.color),
        move |this, _, cx| {
            let id = chat_id.clone();
            this.store.update(cx, |store, cx| store.reveal_thread(id, cx));
        },
    );
    item.detail_parts = vec![said, state];
    item
}

/// A group chat with who said what last.
fn group_item(store: &Store, group: &GroupView) -> Item {
    let said = if group.preview.is_empty() { group.subtitle.clone() } else { group.preview.clone() };
    let state = chat_state(store, &group.group.chat_id, group.needs_you, group.last_at);
    let chat_id = group.group.chat_id.clone();
    let faces = group.faces.iter().map(|member| (member.drawing.clone(), member.color)).collect();
    let mut item = Item::new(
        format!("group-{}", group.group.id),
        group.group.title.clone(),
        format!("{said} · {state}"),
        ItemIcon::Faces(faces),
        move |this, _, cx| {
            let id = chat_id.clone();
            this.store.update(cx, |store, cx| store.reveal_thread(id, cx));
        },
    );
    item.detail_parts = vec![said, state];
    item
}

/// A way the contents are searched, switched on and off beside the search field.
#[derive(Clone, Copy)]
struct OptionToggle {
    id: &'static str,
    symbol: &'static str,
    help: &'static str,
    on: fn(&ContentOptions) -> bool,
    flip: fn(&mut ContentOptions),
}

impl OptionToggle {
    const ALL: [OptionToggle; 3] = [
        OptionToggle {
            id: "match-case",
            symbol: "case-sensitive",
            help: "Match case",
            on: |options| options.case_sensitive,
            flip: |options| options.case_sensitive = !options.case_sensitive,
        },
        OptionToggle {
            id: "whole-word",
            symbol: "whole-word",
            help: "Match whole word",
            on: |options| options.whole_word,
            flip: |options| options.whole_word = !options.whole_word,
        },
        OptionToggle {
            id: "use-regex",
            symbol: "regex",
            help: "Use regular expression",
            on: |options| options.regex,
            flip: |options| options.regex = !options.regex,
        },
    ];
}

/// "Wed, Dec 30 at 9:00 AM", with its year when that isn't this one.
fn snooze_when(until: f64) -> String {
    let year = |time: DateTime<Local>| time.year();
    let this_year = Local.timestamp_opt(until as i64, 0).earliest().map(year) == Some(year(Local::now()));
    if this_year {
        return format::date(until, "EEEMMMdjmm", "%a, %b %-d, %H:%M");
    }
    format::date(until, "EEEyMMMdjmm", "%a, %b %-d, %Y, %H:%M")
}

/// The symbol the appearance is chosen by.
fn appearance_symbol(appearance: Appearance) -> &'static str {
    match appearance {
        Appearance::System => "monitor",
        Appearance::Light => "sun",
        Appearance::Dark => "moon",
    }
}

/// Whether a bot or a group chat rests, waits for the user or works, or else when it last said
/// something.
fn chat_state(store: &Store, chat_id: &str, needs_you: bool, last_at: Option<f64>) -> String {
    let chat = store.threads.get(chat_id);
    if chat.is_some_and(|chat| chat.asleep.is_some()) {
        return "Resting".into();
    }
    if needs_you {
        return "Needs you".into();
    }
    if chat.is_some_and(ThreadInfo::working) {
        return "Working".into();
    }
    last_at.map_or_else(|| "New".into(), |at| capitalized(&ago(at)))
}

fn divider(c: &Colors) -> Div {
    div().h(px(1.)).w_full().flex_shrink_0().bg(SURFACE.border(c))
}

impl Render for CommandPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let sections = self.current(cx);
        let notice = self.notice(cx);
        let height = self.height(&sections, notice.is_some());
        self.follow_entries(&sections, notice, height, cx);
        let results =
            list(self.list.clone(), cx.processor(|this, index, _, cx| this.entry(index, cx))).h(px(height)).w_full();
        let hidden = hidden_list_edges(&self.list);
        let results = with_edge_fades(div().relative().w_full().child(results), hidden, SURFACE.color(c));
        let size = crate::window_frame::content_size(window);
        // The card is there at once; its scrim is the window's, which stays from page to page.
        let card = div()
            .id("command-panel-card")
            .w(px(WIDTH))
            .h_auto()
            .flex()
            .flex_col()
            .bg(SURFACE.color(c))
            .rounded(px(RADIUS))
            .border_1()
            .border_color(c.border_popover)
            .shadow(c.shadow(ShadowSize::Xl, Opacity::ShadowStrongest))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(self.header(cx))
            .child(divider(c))
            .child(results)
            .child(divider(c))
            .child(self.hints(cx));
        deferred(
            anchored().position(crate::window_frame::content_origin(window)).child(
                div()
                    .id("command-panel")
                    .w(size.width)
                    .h(size.height)
                    .relative()
                    .occlude()
                    .flex()
                    .justify_center()
                    .items_start()
                    .pt(px(crate::theme::TOP_BAR + 70.))
                    .capture_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| this.key(event, window, cx)))
                    .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close(cx)))
                    .child(card),
            ),
        )
        .with_priority(1)
    }
}

/// What Go To lists: "12 threads · 2 bots · 1 group".
fn go_to_detail(store: &Store) -> String {
    let threads = store.threads.values().filter(|thread| !thread.is_chat()).count();
    let counted = |count: usize, one: &str| format!("{count} {one}{}", if count == 1 { "" } else { "s" });
    let (bots, groups) = (store.bots.bots.len(), store.bots.groups.len());
    let parts = [(threads, "thread"), (bots, "bot"), (groups, "group")];
    let shown = parts.iter().enumerate().filter(|(index, (count, _))| *index == 0 || *count > 0);
    shown.map(|(_, (count, one))| counted(*count, one)).collect::<Vec<_>>().join(" · ")
}

#[cfg(test)]
mod tests {
    use core::prelude::v1::test;

    use super::*;
    use crate::models::tests::thread;
    use crate::prefs::Prefs;

    /// Go To, open over a store of its own.
    struct GoTo {
        cx: HeadlessAppContext,
        store: Entity<Store>,
        window: WindowHandle<CommandPanel>,
        prefs: std::path::PathBuf,
    }

    impl Drop for GoTo {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.prefs);
        }
    }

    impl GoTo {
        fn open(threads: &[&str]) -> Option<Self> {
            let Some(text) = crate::transcript::canvas::tests::platform_text() else {
                eprintln!("skipped: GPUI has no text system here");
                return None;
            };
            let mut cx = HeadlessAppContext::new(text);
            cx.update(gpui_kit::init);
            let prefs = std::env::temp_dir().join(format!("motile-go-to-{}", uuid::Uuid::new_v4()));
            let store = cx.update(|cx| cx.new(|cx| Store::with_prefs(Prefs::load(prefs.clone()), true, None, cx)));
            let shown = store.clone();
            let window = cx
                .open_window(size(px(900.), px(700.)), |window, cx| {
                    crate::theme::apply(true, window, cx);
                    cx.new(|cx| CommandPanel::new(shown, PanelPage::Threads, window, cx))
                })
                .expect("a window");
            let mut go_to = Self { cx, store, window, prefs };
            go_to.tell(|store, _| {
                store.threads.extend(threads.iter().map(|id| (id.to_string(), thread(id, id, "/api"))));
            });
            Some(go_to)
        }

        /// Changes the store as the core's events do.
        fn tell(&mut self, change: impl FnOnce(&mut Store, u64)) {
            let session = self.panel(|panel| panel.session);
            let store = self.store.clone();
            self.cx.update(|cx| {
                store.update(cx, |store, cx| {
                    change(store, session);
                    cx.notify();
                })
            });
        }

        fn panel<T>(&mut self, read: impl FnOnce(&mut CommandPanel) -> T) -> T {
            self.window.update(&mut self.cx, |panel, _, _| read(panel)).expect("the panel")
        }

        /// The threads of the rows, in capitals those said to be archived, and the row under the keyboard.
        fn shown(&mut self) -> (String, usize) {
            self.window
                .update(&mut self.cx, |panel, _, cx| {
                    let sections = panel.current(cx);
                    let rows = sections.iter().flat_map(|section| &section.items).map(|item| {
                        if item.detail.ends_with("Archived") { item.pick.to_uppercase() } else { item.pick.clone() }
                    });
                    (rows.collect(), panel.highlighted)
                })
                .expect("the panel")
        }
    }

    fn ranked(session: u64, ids: &[&str]) -> Option<Rc<PanelRanking>> {
        let row = |id: &&str| palette::Row {
            kind: RowKind::Thread,
            id: id.to_string(),
            server_id: "studio".into(),
            title: Vec::new(),
            detail: Vec::new(),
            hint: None,
            message: None,
        };
        let sections = vec![palette::Section { title: "Recent".into(), rows: ids.iter().map(row).collect() }];
        Some(Rc::new(PanelRanking { session, query: String::new(), sections, searching: false }))
    }

    fn archived(id: &str) -> ThreadInfo {
        let mut thread = thread(id, id, "/api");
        thread.thread.archived_at = Some(1.);
        thread
    }

    #[test]
    fn go_to_shows_what_changes_with_a_ranking_and_after_it() {
        let Some(mut go_to) = GoTo::open(&["a", "b", "c"]) else { return };
        go_to.tell(|store, session| {
            store.panel_ranking = ranked(session, &["a", "b", "c"]);
            store.threads.insert("b".into(), archived("b"));
        });
        assert_eq!(go_to.shown(), ("aBc".into(), 0));

        go_to.panel(|panel| panel.highlighted = 1);
        go_to.tell(|store, _| {
            store.threads.insert("c".into(), archived("c"));
        });
        assert_eq!(go_to.shown(), ("aBC".into(), 1));

        go_to.tell(|store, session| {
            store.threads.remove("a");
            store.panel_ranking = ranked(session, &["c", "a", "b"]);
        });
        assert_eq!(go_to.shown(), ("CB".into(), 1));
    }
}
