//! The panel that opens over the window to start a thread, open one, add a project, choose a
//! project's icon or run a command, all from the keyboard. ⌘N and the new-thread button open it on the projects when
//! there is more than one, ⌘P on the threads and ⌘K on the commands.

use std::hash::{Hash, Hasher};
use std::rc::Rc;
use std::time::Duration;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::bots::FaceDrawing;
use motile_protocol::wire::{BotColor, BotShape, GitHubState, Repo, RestartWhen};

use crate::models::{
    FolderListing, Project, ProjectImage, Server, ThreadInfo, ago, interruption_label, last_component, shortened,
    waiting_phrase,
};
use crate::panel::state::PanelTab;
use crate::store::bots::NewBotForm;
use crate::store::settings::SettingsSection;
use crate::store::{AddingProject, ComposerScope, PanelPage, Store};
use crate::theme::{Colors, ControlSize, IconSize, Layer, Opacity, Radius, ShadowSize, Surface, TextSize, colors};
use crate::ui::bot_face::{bot_face, face_color, group_faces};
use crate::ui::parts::with_edge_fades;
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
/// The layer the card is, which its rows, bars and key caps lie on.
const SURFACE: Surface = Surface::Popover;

type Action = Rc<dyn Fn(&mut CommandPanel, &mut Window, &mut Context<CommandPanel>)>;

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
    title: String,
    detail: String,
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
        Self {
            id: id.into(),
            title: title.into(),
            detail: detail.into(),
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
        let title_only = self.placeholder_lines == 0 && self.detail.is_empty() && self.detail_parts.is_empty();
        if self.one_line || title_only { ONE_LINE_HEIGHT } else { ROW_HEIGHT }
    }
}

struct Section {
    title: String,
    items: Vec<Item>,
}

/// A row of the list.
enum Entry {
    /// What is said when nothing was found, in the middle of the height it has.
    Empty(String, f32),
    Title(usize),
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
            }),
        ];
        let projects_added = store.read(cx).projects_added;
        let mut panel = Self {
            store,
            start: start.clone(),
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
        self.refresh(cx);
        self.highlighted = self.start_index(cx);
    }

    /// The highlight starts on the first project, past "No project".
    fn start_index(&mut self, cx: &App) -> usize {
        let sections = self.current(cx);
        let first = sections.iter().flat_map(|section| &section.items).find(|item| item.selectable() && !item.one_line);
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
        let mut narrows = true;
        let section = |title: &str, items: Vec<Item>| Section { title: title.to_string(), items };
        let sections = match self.page() {
            _ if self.naming_bot => {
                narrows = false;
                vec![section("New Bot", self.new_bot_items(cx))]
            }
            PanelPage::Projects | PanelPage::DraftProject => {
                let mut items = self.project_items(cx);
                items.push(self.add_project());
                vec![section("Without a Project", self.no_project_items(cx)), section("Projects", items)]
            }
            PanelPage::Threads => {
                let mut items = self.bot_items(cx);
                items.extend(self.group_items(cx));
                items.extend(self.thread_items(cx));
                vec![section("Threads", items)]
            }
            PanelPage::Commands => {
                let mut sections = vec![
                    section("This Bot", self.bot_commands(cx)),
                    section("This Group", self.group_commands(cx)),
                    section("This Thread", self.thread_commands(cx)),
                    section("Commands", self.commands(cx)),
                ];
                // Searching from here looks through everything.
                if !query.is_empty() {
                    sections.push(section("Bots", self.bot_items(cx)));
                    sections.push(section("Group Chats", self.group_items(cx)));
                    sections.push(section("Threads", self.thread_items(cx)));
                    sections.push(section("Start a Thread In", self.project_items(cx)));
                    sections.push(section("Without a Project", self.no_project_items(cx)));
                }
                sections
            }
            PanelPage::Servers => vec![section("Servers", self.server_items(cx))],
            PanelPage::Sources(id) => {
                let title = if self.store.read(cx).live_servers().count() > 1 {
                    format!("Add a Project on {}", self.server_name(&id, cx))
                } else {
                    "Add a Project".into()
                };
                vec![section(&title, self.source_items(&id, cx))]
            }
            PanelPage::NewProject(id) => {
                narrows = false;
                match self.taken_items(&id, cx) {
                    Some((title, items)) => vec![section(&title, items)],
                    None => vec![section("New Project", vec![self.new_project(&id, cx)])],
                }
            }
            PanelPage::Github(id) => {
                narrows = false;
                vec![section("Your GitHub", self.repo_items(&id, cx))]
            }
            PanelPage::GithubSetup(id) => {
                let name = self.server_name(&id, cx);
                let title = if self.store.read(cx).github.get(&id) == Some(&GitHubState::Missing) {
                    format!("GitHub's gh isn't installed on {name}")
                } else {
                    format!("GitHub isn't signed in on {name}")
                };
                vec![section(&title, self.setup_items(&id, cx))]
            }
            PanelPage::Folder(id) => {
                narrows = false;
                vec![section(&format!("Folders on {}", self.server_name(&id, cx)), self.folder_items(&id, cx))]
            }
            PanelPage::Icon(id) => {
                narrows = false;
                let name =
                    self.store.read(cx).project(Some(&id)).map_or("the project".into(), |project| project.name.clone());
                vec![section(&format!("Icon for {name}"), self.icon_items(&id, cx))]
            }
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
                Some(Section { title: section.title, items })
            })
            .collect()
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
    fn no_project_items(&self, cx: &App) -> Vec<Item> {
        let Some(project) = self.store.read(cx).preferred_copy(Project::NO_PROJECT_KEY).cloned() else {
            return Vec::new();
        };
        let servers = self.server_names(&project, cx);
        let id = project.id.clone();
        let pick = self.pick_project();
        let mut item = Item::new(
            format!("project-{}", project.key),
            "New Thread",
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
            "Add a Project",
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

    /// The threads, then the ones agents started, each saying which thread started it.
    fn thread_items(&self, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        let mut started: Vec<&ThreadInfo> =
            store.threads.values().filter(|thread| thread.started_from().is_some()).collect();
        started.sort_by(|one, other| other.updated_at.total_cmp(&one.updated_at));
        store
            .all_threads()
            .filter(|thread| !thread.is_chat())
            .chain(started)
            .map(|thread| {
                let project = store.project(Some(&thread.project_id)).cloned();
                let name = project.as_ref().map_or_else(|| last_component(&thread.cwd), |project| project.name.clone());
                let from = thread
                    .started_from()
                    .and_then(|id| store.threads.get(id))
                    .map(|parent| format!(" · from {}", parent.title))
                    .unwrap_or_default();
                let state = if thread.is_archived() {
                    "archived".to_string()
                } else if thread.section == motile_core::api::Section::Snoozed {
                    "snoozed".to_string()
                } else if thread.out_of_reach && thread.unfinished() {
                    "off".to_string()
                } else if let Some(waits) = thread.waits_for() {
                    waiting_phrase(waits).into()
                } else if thread.working() {
                    "working".into()
                } else if thread.monitoring {
                    "monitoring".into()
                } else if let Some(interruption) = thread.interruption {
                    interruption_label(interruption).0.to_lowercase()
                } else {
                    ago(thread.updated_at)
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
            })
            .collect()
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
                let form = NewBotForm::new(
                    name.clone(),
                    BotShape::ALL[random_below(BotShape::ALL.len())],
                    BotColor::ALL[random_below(BotColor::ALL.len())],
                    Some(server.id.clone()),
                );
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
            "Choose a Face",
            "Its colour and shape, then its name",
            ItemIcon::Symbol("palette"),
            move |this, _, cx| {
                let name = name.clone();
                this.store.update(cx, |store, _| store.open_new_bot(name));
            },
        ));
        items
    }

    /// The bots, awake first, each with what it said last.
    fn bot_items(&self, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        store
            .listed_bots()
            .into_iter()
            .map(|bot| {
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
            })
            .collect()
    }

    /// The group chats, awake first, each with who said what last.
    fn group_items(&self, cx: &App) -> Vec<Item> {
        let store = self.store.read(cx);
        store
            .listed_groups()
            .into_iter()
            .map(|group| {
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
            })
            .collect()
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
        items.push(self.add_project());
        items.push(Item::new(
            "add-server",
            "Add a Server",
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
        self.browse_error = None;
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
        if !matches!(page, PanelPage::Folder(_) | PanelPage::Icon(_)) {
            return;
        }
        self.browses_asked += 1;
        let asked = self.browses_asked;
        let query = self.query_text(cx);
        let panel = cx.entity().downgrade();
        match page {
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
            cx.background_executor().timer(Duration::from_millis(150)).await;
            let _ = this.update(cx, |this, cx| {
                if asked == this.browses_asked && this.browses_answered < asked {
                    this.listing = None;
                    this.images = None;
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
            "escape" => {
                self.close(cx);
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
                let Ok(digit) = digit.parse::<usize>() else { return };
                let sections = self.current(cx);
                let Some(item) =
                    sections.iter().flat_map(|section| &section.items).find(|item| item.shortcut == Some(digit))
                else {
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
        }
    }

    fn empty_text(&self, cx: &App) -> String {
        match self.page() {
            PanelPage::Folder(_) => self.browse_error.clone().unwrap_or("No folders found".into()),
            PanelPage::Icon(_) => self.browse_error.clone().unwrap_or("No images found".into()),
            PanelPage::Github(id) => {
                self.store.read(cx).repo_errors.get(&id).cloned().unwrap_or("No repository found".into())
            }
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
        if matches!(self.page(), PanelPage::Github(_) | PanelPage::Folder(_) | PanelPage::Icon(_)) {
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
                        .surface(SURFACE),
                ),
            )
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
            entries.push(Entry::Title(position));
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
        let text = if placeholder { placeholder_lines(item, placeholder_fill) } else { lines(item, c) };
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
                    .child(
                        div()
                            .size(px(ROW_ICON.side()))
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon),
                    )
                    .child(div().flex_1().min_w_0().child(text))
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
        let github = matches!(self.page(), PanelPage::Github(_));
        div()
            .h(px(40.))
            .px(px(16.))
            .flex()
            .items_center()
            .gap(px(14.))
            .child(hint(&["up", "down"], "Navigate"))
            .when(folder, |hints| hints.child(hint(&["enter"], "Open")).child(hint(&["mod+enter"], "Add")))
            .when(!folder, |hints| hints.child(hint(&["enter"], "Select")))
            .when(github, |hints| hints.child(hint(&["mod+r"], "Refresh")))
            .when(self.pages.len() > 1, |hints| hints.child(hint(&["backspace"], "Back")))
            .child(hint(&["escape"], "Close"))
    }
}

/// The title and the detail, or the detail's parts between dots.
fn lines(item: &Item, c: &Colors) -> Div {
    let title = div()
        .h(px(TITLE_HEIGHT))
        .text_size(TextSize::Md)
        .line_height(px(TITLE_HEIGHT))
        .truncate()
        .child(item.title.clone());
    if item.one_line {
        return div().flex().items_center().gap(px(DOT_GAP)).min_w_0().child(title.flex_shrink_0()).when(
            !item.detail_parts.is_empty(),
            |line| {
                line.child(div().text_size(TextSize::Xs).text_color(c.muted_stronger_foreground).child("·"))
                    .child(detail_parts(&item.detail_parts, c).min_w_0())
            },
        );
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

/// Whether a bot or a group chat rests, waits for the user or works, or else when it last said
/// something.
fn chat_state(store: &Store, chat_id: &str, needs_you: bool, last_at: Option<f64>) -> String {
    let chat = store.threads.get(chat_id);
    if chat.is_some_and(|chat| chat.asleep.is_some()) {
        return "resting".into();
    }
    if needs_you {
        return "needs you".into();
    }
    if chat.is_some_and(ThreadInfo::working) {
        return "working".into();
    }
    last_at.map_or_else(|| "new".into(), ago)
}

/// A number from 0 to `below`, for a new bot's face.
fn random_below(below: usize) -> usize {
    uuid::Uuid::new_v4().as_bytes()[0] as usize % below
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
        let above = (-self.list.scroll_px_offset_for_scrollbar().y).max(px(0.));
        let below = (self.list.max_offset_for_scrollbar().y - above).max(px(0.));
        let results = with_edge_fades(div().relative().w_full().child(results), (above, below), SURFACE.color(c));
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
