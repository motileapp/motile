//! One section of the settings: its groups of rows, and the way to the group a search picked.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::alerts::{Mode, Settings as NotificationSettings};
use motile_core::all_servers::AllServersView;
use motile_core::api::{SyncState, SyncView};
use motile_core::bots;
use motile_core::computer_use::OpenSettings;
use motile_core::link::State;
use motile_core::snooze::Times;
use motile_protocol::wire::{
    AccountSwitching, Agent, AgentAccount, ContinueSettings, PullRequestSettings, WorktreeCleanup, WriterPurpose,
};

use super::account_sheet::AccountSheet;
use super::agent_gateway::AgentGatewayPage;
use super::backup_sheet::BackupSheet;
use super::keybindings::KeybindingsPage;
use super::layout::{
    Cut, END_ROOM, FOLD_INDENT, GROUP_GAP, HALF_GAP, INSET, Lit, PAGE_PADDING, ROW_GAP, Targets, chipped_label, column,
    fold_row, footed_label, found_label, found_title, group, item_group, label, large_outset, more, note, row,
    row_outset, row_with, switch_row, target,
};
use super::links::{LinksCanvas, server_target};
use super::mcp_gateway::McpGatewayPage;
use super::relay_sheet::RelaySheet;
use super::server_icon_sheet::ServerIconSheet;
use super::sign_in_group::sign_in_group;
use super::voice::{ProjectWordsSheet, VoicePage};
use super::voice_key_sheet::VoiceKeySheet;
use crate::composer::{effort_label, effort_symbol};
use crate::format;
use crate::models::{
    self, AgentAccountExt, AgentRelease, AgentReleaseExt, ModelInfoExt, Project, Server, agent_name, new_account,
};
use crate::sidebar::{AppUpdateRow, ServerUpdateStatus};
use crate::store::integrations::Integration;
use crate::store::settings::{
    BOT_ALERTS, NO_BOT_TAKERS_CAPTION, PULL_DEFAULT_BRANCH_CAPTION, RANDOM_BRANCH_SUFFIX_CAPTION,
    RESTORED_BOTS_CAPTION, SettingsSection, THREAD_ALERTS,
};
use crate::store::{PanelPage, Store};
use crate::theme::{self, Appearance, ControlSize, IconSize, Layer, Radius, Surface, TextSize, colors};
use crate::ui::bot_face::{bot_face, face_color};
use crate::ui::menu::Menu;
use crate::ui::modal::{Answer, Confirmation, confirmation, modal, present_sheet, presented};
use crate::ui::motion::{SPRING, Tween, spring};
use crate::ui::{
    ActionButton, ActionMenu, CARD_STACK_GAP, Chip, InputField, Spinner, Switch, TextArea, Variant, beside,
    card_default, divider_on, icons, logos, stacked_card, tabular_numbers, text_area_state, tooltip,
};
use crate::updater::UpdateState;

/// A setting turned on for every server, those linked later too: whether it is, and how to change it.
type EveryServer = (fn(&AllServersView) -> bool, fn(&mut AllServersView, bool));

/// What a row's menu runs, kept for each time the menu is built again.
type Run = Rc<dyn Fn(&mut Window, &mut App)>;

/// The size of a removed server's bot's face.
const BOT_FACE: IconSize = IconSize::Sm;
/// How far the page fades in under the top bar.
const FADE: f32 = 20.;
/// The size of an agent's icon.
const AGENT_ICON: IconSize = IconSize::Md;
/// The side of an integration's logo tile, and the room between it and the integration's name.
const LOGO_TILE: f32 = 32.;
const LOGO_GAP: f32 = 12.;
const NOTIFICATION_MODES: [Mode; 4] = [Mode::Off, Mode::Notifications, Mode::Sound, Mode::NotificationsAndSound];
/// One of the switches of the notification settings: the setting it turns on and off.
type NotificationSetting = fn(&mut NotificationSettings) -> &mut bool;
/// A switch of the alerts the user wants: its title and its setting.
type AlertChoiceRow = (&'static str, NotificationSetting);
const THREAD_ALERT_ROWS: [AlertChoiceRow; 8] = [
    ("Finished", |settings| &mut settings.choices.finished),
    ("Failed", |settings| &mut settings.choices.failed),
    ("Needs approval", |settings| &mut settings.choices.approval),
    ("Has a question", |settings| &mut settings.choices.question),
    ("Has a plan", |settings| &mut settings.choices.plan),
    ("Waits on a dialog", |settings| &mut settings.choices.dialog),
    ("Usage limit reached", |settings| &mut settings.choices.limit),
    ("Highlighted for you", |settings| &mut settings.choices.highlight),
];
const BOT_ALERT_ROWS: [AlertChoiceRow; 7] = [
    ("Replied", |settings| &mut settings.choices.bot_replied),
    ("Ran a routine", |settings| &mut settings.choices.bot_routine),
    ("Group chat replies", |settings| &mut settings.choices.group_replied),
    ("Failed", |settings| &mut settings.choices.bot_failed),
    ("Needs you", |settings| &mut settings.choices.bot_waits),
    ("Usage limit reached", |settings| &mut settings.choices.bot_limit),
    ("Highlighted for you", |settings| &mut settings.choices.bot_highlight),
];
const SHOW_IN_FILES: &str = if cfg!(target_os = "macos") {
    "Show in Finder"
} else if cfg!(windows) {
    "Show in Explorer"
} else {
    "Show in Files"
};

/// What the settings take away once the user says so: a server, a server with every copy of its
/// threads, a project, an agent's account, the backup, the relay or the user's snooze times.
#[derive(Clone)]
enum Removal {
    Server(Box<Server>),
    ServerCompletely(Box<Server>),
    Project(Box<Project>),
    Account(Box<(AgentAccount, Server)>),
    Backup,
    Relay,
    SnoozeTimes,
}

impl Removal {
    fn title(&self) -> String {
        match self {
            Removal::Server(server) => format!("Unlink “{}”?", server.short_name),
            Removal::ServerCompletely(server) => format!("Delete “{}”?", server.short_name),
            Removal::Project(project) => format!("Remove “{}”?", project.name),
            Removal::Account(pair) => format!("Remove “{} · {}”?", agent_name(pair.0.agent), pair.0.name),
            Removal::Backup => "Turn Off the Backup?".into(),
            Removal::Relay => "Reset the Relay to Default?".into(),
            Removal::SnoozeTimes => "Reset the Snooze Times?".into(),
        }
    }

    fn message(&self, store: &Store) -> String {
        match self {
            Removal::Server(server) => format!(
                "Your account lets go of {}. Its threads stay readable, and can go on, from the copies your other servers keep. If it is your only server, nothing is kept. What is on it stays there.",
                server.short_name
            ),
            Removal::ServerCompletely(server) => format!(
                "{name} leaves your account and every copy of its threads is deleted, on all your servers and clients{backup}. What is on {name} itself stays there.",
                name = server.short_name,
                backup = if store.backup.as_ref().is_some_and(|backup| backup.bucket.is_some()) { " and in your backup" } else { "" },
            ),
            Removal::Project(project) => {
                let server = store.server(Some(&project.server_id)).map_or("its server", |server| server.short_name.as_str());
                format!("{} leaves your clients. Its folder stays on {server} with everything in it.", project.name)
            }
            Removal::Account(pair) => format!(
                "Its threads move to the default account on {}. Its folder and its sign-in stay there.",
                pair.1.short_name
            ),
            Removal::Backup => "Your servers stop backing up to the bucket and sync through your clients again. What is in the bucket stays there.".into(),
            Removal::Relay => "Every device of your account goes back to Motile's relay when it can't connect directly.".into(),
            Removal::SnoozeTimes => "Tomorrow and Next Week go back to the times Motile comes with, on every device.".into(),
        }
    }

    fn answer(&self) -> &'static str {
        match self {
            Removal::ServerCompletely(_) => "Delete",
            Removal::Server(_) => "Unlink",
            Removal::Backup => "Turn Off",
            Removal::Relay | Removal::SnoozeTimes => "Reset",
            _ => "Remove",
        }
    }

    fn run(&self, store: &mut Store) {
        match self {
            Removal::Server(server) => store.remove_server(server),
            Removal::ServerCompletely(server) => store.delete_server_completely(server),
            Removal::Project(project) => store.remove_project(project),
            Removal::Account(pair) => store.remove_agent_account(&pair.0, &pair.1),
            Removal::Backup => store.set_backup(None, |_, _| {}),
            Removal::Relay => store.use_iroh_relays(),
            Removal::SnoozeTimes => store.reset_snooze_times(),
        }
    }
}

pub struct SettingsPage {
    store: Entity<Store>,
    branch_editors: HashMap<String, Entity<BranchInstructions>>,
    setup: Option<Entity<SetupSheet>>,
    project_words: Option<Entity<ProjectWordsSheet>>,
    account: Option<Entity<AccountSheet>>,
    backup: Option<Entity<BackupSheet>>,
    relay: Option<Entity<RelaySheet>>,
    voice_key: Option<Entity<VoiceKeySheet>>,
    server_icon: Option<Entity<ServerIconSheet>>,
    removal: Option<Removal>,
    keybindings: Option<Entity<KeybindingsPage>>,
    /// The links between the servers, while their section is open.
    links: Option<Entity<LinksCanvas>>,
    agent_gateway: Option<Entity<AgentGatewayPage>>,
    mcp_gateway: Option<Entity<McpGatewayPage>>,
    voice: Option<Entity<VoicePage>>,
    /// The settings whose servers' own switches are shown.
    unfolded: HashSet<&'static str>,
    project_query: Entity<InputState>,
    scroll: ScrollHandle,
    /// Where the page scrolls on its way to what a search picked.
    scrolling: Option<Tween>,
    _subscriptions: Vec<Subscription>,
}

impl SettingsPage {
    pub fn new(store: Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        store.update(cx, |store, _| store.refresh_media_storage());
        let project_query = cx.new(|cx| InputState::new(window, cx).placeholder("Search projects"));
        let subscriptions = vec![
            cx.observe_in(&store, window, |this, _, window, cx| {
                this.follow_servers(window, cx);
                cx.notify();
            }),
            cx.subscribe(&project_query, |_, _, _: &InputEvent, cx| cx.notify()),
        ];
        let mut page = Self {
            store,
            branch_editors: HashMap::new(),
            setup: None,
            project_words: None,
            account: None,
            backup: None,
            relay: None,
            voice_key: None,
            server_icon: None,
            removal: None,
            keybindings: None,
            links: None,
            agent_gateway: None,
            mcp_gateway: None,
            voice: None,
            unfolded: HashSet::new(),
            project_query,
            scroll: ScrollHandle::new(),
            scrolling: None,
            _subscriptions: subscriptions,
        };
        page.follow_servers(window, cx);
        page
    }

    /// Each server that names branches has its own box for how.
    fn follow_servers(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let servers: Vec<Server> =
            self.store.read(cx).servers.iter().filter(|server| names_branches(server)).cloned().collect();
        self.branch_editors.retain(|id, _| servers.iter().any(|server| &server.id == id));
        for server in servers {
            match self.branch_editors.get(&server.id) {
                Some(editor) => editor.update(cx, |editor, cx| editor.follow(&server, window, cx)),
                None => {
                    let store = self.store.clone();
                    let editor = cx.new(|cx| BranchInstructions::new(store, &server, window, cx));
                    self.branch_editors.insert(server.id.clone(), editor);
                }
            }
        }
    }

    /// Asks before the removal, and goes ahead only when the user says so.
    fn ask_removal(page: &WeakEntity<Self>, removal: Removal) -> Run {
        let page = page.clone();
        Rc::new(move |_, cx| {
            let removal = removal.clone();
            let _ = page.update(cx, |page, cx| {
                page.removal = Some(removal);
                cx.notify();
            });
        })
    }

    fn general(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let groups = vec![
            self.account(cx),
            self.updates(cx),
            self.appearance(cx),
            self.messages(cx),
            self.sidebar(cx),
            self.threads(cx),
            self.snooze(cx),
            self.transcript(cx),
            self.storage(cx),
            self.log(cx),
        ];
        sign_in_group(&self.store, cx).into_iter().chain(groups).collect()
    }

    fn account(&self, cx: &mut Context<Self>) -> AnyElement {
        let account = self.store.read(cx).account.clone();
        let email = account.user.as_ref().map(|user| user.email.clone()).unwrap_or_default();
        let signed_in_as = if account.signed_in { email } else { "Not signed in".into() };
        let mut trailing = Vec::new();
        if account.signed_in {
            let store = self.store.clone();
            trailing.push(
                large("sign-out", "Sign Out")
                    .on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            store.sign_out(cx);
                            cx.notify();
                        })
                    })
                    .into_any_element(),
            );
        }
        let leading = label("Signed in as", Some(signed_in_as), None, Cut::Middle, cx);
        group("account", "Account", None, true, vec![row(vec![leading], trailing).into_any_element()], cx)
    }

    fn updates(&self, cx: &mut Context<Self>) -> AnyElement {
        let (state, checking, current) = {
            let updater = &self.store.read(cx).updater;
            (updater.state.clone(), updater.checking, updater.current)
        };
        let store = self.store.clone();
        let check = large("check-updates", "Check for Updates")
            .pending(checking)
            .on_click(move |_, _, cx| store.update(cx, |store, cx| store.updater.check(true, cx)));
        let leading = label(format!("Motile {current}"), None, None, Cut::Wraps, cx);
        let mut rows = vec![row(vec![leading], vec![check.into_any_element()]).into_any_element()];
        if state != UpdateState::Idle || checking {
            rows.push(divider_on(Surface::Card, cx).into_any_element());
            let update = AppUpdateRow::new(&self.store)
                .variant(Variant::Outline)
                .size(ControlSize::Large)
                .surface(Surface::Card);
            let vertical = (super::layout::ROW_HEIGHT - ControlSize::Large.height()) / 2.;
            rows.push(
                div().pl(px(INSET)).pr(px(INSET - large_outset())).py(px(vertical)).child(update).into_any_element(),
            );
        }
        group("updates", "Updates", None, true, rows, cx)
    }

    fn appearance(&self, cx: &mut Context<Self>) -> AnyElement {
        let chosen = self.store.read(cx).prefs.get::<Appearance>("appearance").unwrap_or_default();
        let store = self.store.clone();
        let menu = ActionMenu::new("appearance", chosen.label(), move |_, _| {
            Appearance::ALL.iter().fold(Menu::new(), |menu, appearance| {
                let (store, appearance) = (store.clone(), *appearance);
                menu.item(appearance.label(), move |_, cx| {
                    store.update(cx, |store, cx| {
                        store.prefs.set("appearance", appearance);
                        cx.notify();
                    })
                })
            })
        })
        .button(outline);
        let leading = found_label("appearance", "Theme", None, cx);
        let rows = vec![row(vec![leading], vec![menu.into_any_element()]).into_any_element()];
        item_group("appearance", "Appearance", None, true, rows, cx)
    }

    fn messages(&self, cx: &mut Context<Self>) -> AnyElement {
        let steers = self.store.read(cx).steers();
        let description = if steers {
            "The agent reads it at once, in the turn that runs."
        } else {
            "Waits for the turn to end and starts the next one."
        };
        let store = self.store.clone();
        let picker = ActionMenu::new("steers", if steers { "Steer" } else { "Queue" }, move |_, _| {
            let choose = |steers: bool| {
                let store = store.clone();
                move |_: &mut Window, cx: &mut App| {
                    store.update(cx, |store, cx| {
                        store.set_steers(steers);
                        cx.notify();
                    })
                }
            };
            Menu::new().item("Queue", choose(false)).item("Steer", choose(true))
        })
        .button(outline);
        let leading = found_label("messages", "Sent while the agent works", Some(description.into()), cx);
        let rows = vec![row(vec![leading], vec![picker.into_any_element()]).into_any_element()];
        item_group("messages", "Messages", None, true, rows, cx)
    }

    /// Whether working threads have a shelf of their own at the bottom of the sidebar.
    fn sidebar(&self, cx: &mut Context<Self>) -> AnyElement {
        let on = self.store.read(cx).working_shelf();
        let store = self.store.clone();
        let switch = Switch::new("working-shelf", on).on_change(move |on, _, cx| {
            store.update(cx, |store, cx| {
                store.set_working_shelf(on);
                cx.notify();
            })
        });
        let description = "Show working threads on their own shelf.";
        let leading = found_label("working-shelf", "Working shelf", Some(description.into()), cx);
        let rows = vec![switch_row(vec![leading], switch).into_any_element()];
        item_group("working-shelf", "Sidebar", None, true, rows, cx)
    }

    /// After how long a thread the user read and nothing happened in since is archived.
    fn threads(&self, cx: &mut Context<Self>) -> AnyElement {
        let days = self.store.read(cx).auto_archive_days();
        let store = self.store.clone();
        let menu = ActionMenu::new("auto-archive", auto_archive_label(days), move |_, _| {
            AUTO_ARCHIVE_CHOICES.iter().fold(Menu::new(), |menu, days| {
                let (store, days) = (store.clone(), *days);
                menu.item(auto_archive_label(days), move |_, cx| {
                    store.update(cx, |store, cx| {
                        store.set_auto_archive_days(days);
                        cx.notify();
                    })
                })
            })
        })
        .button(outline);
        let description = "Archive the threads you've read once nothing has happened in them for this long.";
        let leading = found_label("auto-archive", "Archive read threads", Some(description.into()), cx);
        let rows = vec![row(vec![leading], vec![menu.into_any_element()]).into_any_element()];
        item_group("auto-archive", "Threads", None, true, rows, cx)
    }

    /// When the snooze menus' days wake, and the way back to Motile's own times.
    fn snooze(&self, cx: &mut Context<Self>) -> AnyElement {
        let times = self.store.read(cx).snooze_times();
        let day = |title: &'static str, menu: ActionMenu| {
            let leading = label(title, None, None, Cut::Wraps, cx);
            row(vec![leading], vec![menu.into_any_element()]).into_any_element()
        };
        let tomorrow = self.snooze_time("snooze-tomorrow", &times.tomorrow, |times, at| times.tomorrow = at);
        let next_week = self.snooze_time("snooze-next-week", &times.next_week, |times, at| times.next_week = at);
        let ask = Self::ask_removal(&cx.weak_entity(), Removal::SnoozeTimes);
        let reset = large("snooze-reset", "Reset")
            .disabled(!self.store.read(cx).snooze_times_changed())
            .on_click(move |_, window, cx| ask(window, cx));
        let default_times = label("Default times", None, None, Cut::Wraps, cx);
        let rows = vec![
            day("Tomorrow", tomorrow),
            divider_on(Surface::Card, cx).into_any_element(),
            day("Next Week (Monday)", next_week),
            divider_on(Surface::Card, cx).into_any_element(),
            row(vec![default_times], vec![reset.into_any_element()]).into_any_element(),
        ];
        let caption = "The time of day a snoozed thread wakes, on every device.";
        group("snooze", "Snooze", Some(caption), true, rows, cx)
    }

    /// The menu of a day's times, half an hour apart.
    fn snooze_time(&self, id: &'static str, at: &str, set: fn(&mut Times, String)) -> ActionMenu {
        let store = self.store.clone();
        let menu = ActionMenu::new(id, clock_title(at), move |_, _| {
            let times = (0..48).map(|half| format!("{:02}:{:02}", half / 2, half % 2 * 30));
            times.fold(Menu::new(), |menu, at| {
                let store = store.clone();
                menu.item(clock_title(&at), move |_, cx| {
                    store.update(cx, |store, cx| {
                        store.change_snooze_times(|times| set(times, at.clone()));
                        cx.notify();
                    })
                })
            })
        });
        menu.button(outline)
    }

    /// Whether a finished turn ends with the files it changed.
    fn transcript(&self, cx: &mut Context<Self>) -> AnyElement {
        let on = self.store.read(cx).shows_turn_changes();
        let store = self.store.clone();
        let switch = Switch::new("turn-changes", on).on_change(move |on, _, cx| {
            store.update(cx, |store, cx| {
                store.set_shows_turn_changes(on);
                cx.notify();
            })
        });
        let description = "Show the files each turn changed at its end.";
        let leading = found_label("turn-changes", "Turn changes", Some(description.into()), cx);
        let rows = vec![switch_row(vec![leading], switch).into_any_element()];
        item_group("turn-changes", "Transcript", None, true, rows, cx)
    }

    /// The servers keep every image and video; the ones kept here only make threads open with them.
    fn storage(&self, cx: &mut Context<Self>) -> AnyElement {
        let storage = self.store.read(cx).media_storage;
        let description = match &storage {
            Some(storage) => {
                format!(
                    "{} of {} on {}. Your servers keep them all.",
                    format::bytes(storage.used),
                    format::bytes(storage.limit),
                    crate::models::THIS_DEVICE
                )
            }
            None => format!("Kept on {} so threads open with them", crate::models::THIS_DEVICE),
        };
        let store = self.store.clone();
        let clear = large("clear-media", "Clear").disabled(storage.map_or(0, |storage| storage.used) == 0).on_click(
            move |_, _, cx| {
                crate::media::MediaFiles::clear(cx);
                store.update(cx, |store, _| store.clear_media());
            },
        );
        let leading = found_label("storage", "Images and videos", Some(description), cx);
        let rows = vec![row(vec![leading], vec![clear.into_any_element()]).into_any_element()];
        item_group("storage", "Storage", None, true, rows, cx)
    }

    fn log(&self, cx: &mut Context<Self>) -> AnyElement {
        let file = motile_core::log::file(&self.store.read(cx).data_dir);
        let show = large("show-log", SHOW_IN_FILES).on_click(move |_, _, cx| cx.reveal_path(&file));
        let description = format!(
            "What Motile did on {}, such as connecting to your servers. It helps look into a problem.",
            crate::models::THIS_DEVICE
        );
        let leading = found_label("log", "Log", Some(description), cx);
        let rows = vec![row(vec![leading], vec![show.into_any_element()]).into_any_element()];
        item_group("log", "Troubleshooting", None, true, rows, cx)
    }

    /// How alerts reach the user, and which ones.
    fn notifications(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let settings = self.store.read(cx).notifications;
        let store = self.store.clone();
        let menu = ActionMenu::new("notification-mode", mode_label(settings.mode), move |_, _| {
            NOTIFICATION_MODES.iter().fold(Menu::new(), |menu, mode| {
                let (store, mode) = (store.clone(), *mode);
                menu.item(mode_label(mode), move |_, cx| {
                    store.update(cx, |store, cx| {
                        store.set_notification_settings(NotificationSettings { mode, ..store.notifications });
                        cx.notify();
                    })
                })
            })
        })
        .button(outline);
        let caption = "Alerts from your agents, bots and group chats.";
        let mode = found_label("notifications", "Notifications", Some(caption.into()), cx);
        let toasts =
            found_label("toasts", "In-app notifications", Some("When you're looking at another thread.".into()), cx);
        let rows = vec![
            row(vec![mode], vec![menu.into_any_element()]).into_any_element(),
            divider_on(Surface::Card, cx).into_any_element(),
            div()
                .relative()
                .child(target("toasts"))
                .child(switch_row(
                    vec![toasts],
                    self.notification_switch("toasts", |settings| &mut settings.toasts, cx),
                ))
                .into_any_element(),
        ];
        vec![
            item_group("notifications", "Delivery", None, true, rows, cx),
            self.alert_choices("alert-threads", THREAD_ALERTS, &THREAD_ALERT_ROWS, cx),
            self.alert_choices("alert-bots", BOT_ALERTS, &BOT_ALERT_ROWS, cx),
        ]
    }

    fn alert_choices(
        &self,
        id: &'static str,
        title: &'static str,
        rows: &[AlertChoiceRow],
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut choices = Vec::new();
        for (index, &(title, setting)) in rows.iter().enumerate() {
            let switch = self.notification_switch((id, index), setting, cx);
            let label = label(title, None, None, Cut::Wraps, cx);
            choices.push(switch_row(vec![label], switch).into_any_element());
            if index + 1 < rows.len() {
                choices.push(divider_on(Surface::Card, cx).into_any_element());
            }
        }
        group(id, title, None, true, choices, cx)
    }

    fn notification_switch(
        &self,
        id: impl Into<ElementId>,
        setting: NotificationSetting,
        cx: &mut Context<Self>,
    ) -> Switch {
        let mut settings = self.store.read(cx).notifications;
        let store = self.store.clone();
        Switch::new(id, *setting(&mut settings)).on_change(move |on, _, cx| {
            store.update(cx, |store, cx| {
                let mut settings = store.notifications;
                *setting(&mut settings) = on;
                store.set_notification_settings(settings);
                cx.notify();
            })
        })
    }

    fn servers(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let (servers, removed): (Vec<Server>, Vec<Server>) =
            self.store.read(cx).servers.iter().cloned().partition(|server| !server.removed);
        let page = cx.weak_entity();
        let mut rows = Vec::new();
        for (index, server) in servers.iter().enumerate() {
            let half = HALF_GAP;
            let status = ServerUpdateStatus::new(&self.store, server)
                .agents(false)
                .variant(Variant::Outline)
                .size(ControlSize::Large)
                .surface(Surface::Card)
                .margin(beside(0., half));
            let remove = Self::ask_removal(&page, Removal::Server(Box::new(server.clone())));
            let delete = Self::ask_removal(&page, Removal::ServerCompletely(Box::new(server.clone())));
            let (icon_page, icon_server) = (page.clone(), server.id.clone());
            let menu = more(("server-menu", index), format!("What to do with {}", server.name), move |_, _| {
                let (remove, delete) = (remove.clone(), delete.clone());
                let (page, server_id) = (icon_page.clone(), icon_server.clone());
                Menu::new()
                    .symbol_item("Choose Icon", "image", move |_, cx| {
                        let _ = page.update(cx, |page, cx| page.open_server_icon_sheet(server_id.clone(), cx));
                    })
                    .separator()
                    .symbol_item("Unlink Server", "unlink", move |window, cx| remove(window, cx))
                    .symbol_item("Delete", "trash-2", move |window, cx| delete(window, cx))
            })
            .margin(beside(half, 0.));
            let availability = availability(&self.store, index, server).margin(beside(half, half));
            let leading = server_summary(server, cx);
            let trailing = if server.deleting {
                deleting_button(("server-deleting", index), ControlSize::Large).into_any_element()
            } else {
                div().flex().items_center().child(status).child(availability).child(menu).into_any_element()
            };
            if index > 0 {
                rows.push(divider_on(Surface::Card, cx).into_any_element());
            }
            let row = row(vec![leading], vec![trailing]).relative();
            rows.push(row.child(target(server_target(&server.id))).into_any_element());
        }
        let store = self.store.clone();
        let add = add_button("add-server", "Add Server").on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                store.shows_add_server = true;
                cx.notify();
            })
        });
        let mut parts = vec![div().flex().child(add).into_any_element()];
        if !rows.is_empty() {
            parts.push(card_default(div().flex().flex_col(), cx).children(rows).into_any_element());
        }
        let mut groups = vec![group("servers", "Servers", None, false, parts, cx)];
        groups.extend(self.links.clone().map(|links| {
            let caption = "A server's threads and bots work on the servers it controls too.";
            group("links", "Connect Servers", Some(caption), false, vec![links.into_any_element()], cx)
        }));
        groups.extend(self.backup(cx));
        groups.push(self.relay(cx));
        groups.extend(self.auto_updating(cx));
        groups.extend(self.continuing(cx));
        groups.extend(self.account_switching(cx));
        groups.extend(self.computer_use(cx));
        groups.extend(self.answering_dialogs(cx));
        groups.extend(self.auto_approving(cx));
        groups.extend(self.full_disk_access(cx));
        groups.extend(self.removed_servers(&removed, cx));
        groups
    }

    /// The account's own iroh relay, which its devices reach each other through in place of Motile's.
    fn relay(&self, cx: &mut Context<Self>) -> AnyElement {
        let relay = self.store.read(cx).account.relay.clone();
        let on = relay.is_some();
        let page = cx.weak_entity();
        let open = large("relay-edit", if on { "Edit" } else { "Set Up" }).on_click(move |_, window, cx| {
            let _ = page.update(cx, |page, cx| page.open_relay_sheet(window, cx));
        });
        let cut = if on { Cut::Middle } else { Cut::Wraps };
        let description = relay.unwrap_or_else(|| "Motile's relay".into());
        let leading = label("Relay", Some(description), Some("radio-tower"), cut, cx);
        let trailing = if on {
            let half = HALF_GAP;
            let reset = Self::ask_removal(&cx.weak_entity(), Removal::Relay);
            let menu = more("relay-menu", "What to do with the relay", move |_, _| {
                let reset = reset.clone();
                Menu::new().symbol_item("Reset to Default", "undo-2", move |window, cx| reset(window, cx))
            })
            .margin(beside(half, 0.));
            div().flex().items_center().child(open.margin(beside(0., half))).child(menu).into_any_element()
        } else {
            open.into_any_element()
        };
        let caption = on.then_some(
            "Your servers, clients and gateway reach each other through it when they can't connect directly.",
        );
        let rows = vec![row(vec![leading], vec![trailing]).into_any_element()];
        group("relay", "Relay", caption, true, rows, cx)
    }

    fn open_relay_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (store, page) = (self.store.clone(), cx.weak_entity());
        self.relay = Some(cx.new(|cx| RelaySheet::new(store, page, window, cx)));
        cx.notify();
    }

    pub fn close_relay_sheet(&mut self, cx: &mut Context<Self>) {
        self.relay = None;
        cx.notify();
    }

    fn open_server_icon_sheet(&mut self, server_id: String, cx: &mut Context<Self>) {
        let (store, page) = (self.store.clone(), cx.weak_entity());
        self.server_icon = Some(cx.new(|_| ServerIconSheet::new(store, page, server_id)));
        cx.notify();
    }

    pub fn close_server_icon_sheet(&mut self, cx: &mut Context<Self>) {
        self.server_icon = None;
        cx.notify();
    }

    /// The account's S3 bucket, which every server backs up to and syncs through.
    fn backup(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let backup = self.store.read(cx).backup.clone()?;
        let on = backup.bucket.is_some();
        let page = cx.weak_entity();
        let open = large("backup-edit", if on { "Edit" } else { "Set Up" }).on_click(move |_, window, cx| {
            let _ = page.update(cx, |page, cx| page.open_backup_sheet(window, cx));
        });
        let cut = if on { Cut::Middle } else { Cut::Wraps };
        let leading = label("S3 bucket", Some(backup.description), Some("cloud-upload"), cut, cx);
        let trailing = if on {
            let half = HALF_GAP;
            let turn_off = Self::ask_removal(&cx.weak_entity(), Removal::Backup);
            let menu = more("backup-menu", "What to do with the backup", move |_, _| {
                let turn_off = turn_off.clone();
                Menu::new().symbol_item("Turn Off", "ban", move |window, cx| turn_off(window, cx))
            })
            .margin(beside(half, 0.));
            div().flex().items_center().child(open.margin(beside(0., half))).child(menu).into_any_element()
        } else {
            open.into_any_element()
        };
        let caption = on.then_some("Your servers keep their threads, images and files in it, and sync through it.");
        let rows = vec![row(vec![leading], vec![trailing]).into_any_element()];
        Some(group("backup", "Backup", caption, true, rows, cx))
    }

    fn open_backup_sheet(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (store, page) = (self.store.clone(), cx.weak_entity());
        self.backup = Some(cx.new(|cx| BackupSheet::new(store, page, window, cx)));
        cx.notify();
    }

    pub fn close_backup_sheet(&mut self, cx: &mut Context<Self>) {
        self.backup = None;
        cx.notify();
    }

    /// The servers removed from the account, whose threads the other servers keep copies of, to
    /// delete those copies too, and whose bots a connected server can take over.
    fn removed_servers(&self, removed: &[Server], cx: &mut Context<Self>) -> Option<AnyElement> {
        if removed.is_empty() {
            return None;
        }
        let page = cx.weak_entity();
        let mut rows = Vec::new();
        for (index, server) in removed.iter().enumerate() {
            let delete = Self::ask_removal(&page, Removal::ServerCompletely(Box::new(server.clone())));
            let takers = self.bot_takers(server, cx);
            let label = removed_server_label(server, !takers.is_empty(), cx);
            let (store, origin) = (self.store.clone(), server.id.clone());
            let menu = more(("removed-server-menu", index), format!("What to do with {}", server.name), move |_, _| {
                let delete = delete.clone();
                let mut menu = Menu::new();
                for (taker, name) in &takers {
                    let (store, origin, taker) = (store.clone(), origin.clone(), taker.clone());
                    menu = menu.symbol_item(format!("Restore Bots to {name}"), "archive-restore", move |_, cx| {
                        store.update(cx, |store, cx| {
                            store.restore_bots(&origin, &taker);
                            cx.notify();
                        })
                    });
                }
                menu.when(!takers.is_empty(), Menu::separator)
                    .symbol_item("Delete", "trash-2", move |window, cx| delete(window, cx))
            });
            let restoring = self.store.read(cx).restoring_bots.contains(&server.id);
            let trailing = if server.deleting {
                deleting_button(("removed-server-deleting", index), ControlSize::Regular).into_any_element()
            } else if restoring {
                ActionButton::new(("removed-server-restoring", index), "Restore Bots")
                    .variant(Variant::Outline)
                    .size(ControlSize::Regular)
                    .pending(true)
                    .pending_title("Restoring")
                    .into_any_element()
            } else {
                menu.into_any_element()
            };
            rows.push(row(vec![label], vec![trailing]).into_any_element());
            if index + 1 < removed.len() {
                rows.push(divider_on(Surface::Card, cx).into_any_element());
            }
        }
        Some(group("removed-servers", "Unlinked Servers", None, true, rows, cx))
    }

    /// The connected servers that can take over a removed server's bots, by id with their names.
    fn bot_takers(&self, server: &Server, cx: &App) -> Vec<(String, String)> {
        if server.copied_bots.is_empty() {
            return Vec::new();
        }
        let store = self.store.read(cx);
        server
            .bot_takers
            .iter()
            .filter_map(|id| Some((id.clone(), store.server(Some(id.as_str()))?.name.clone())))
            .collect()
    }

    /// Whether each server installs each new release by itself.
    fn auto_updating(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let servers: Vec<Server> = self
            .store
            .read(cx)
            .servers
            .iter()
            .filter(|server| server.connected() && server.auto_update.is_some())
            .cloned()
            .collect();
        if servers.is_empty() {
            return None;
        }
        let rows = self.server_switches(
            "auto-update",
            &servers,
            (|all| all.auto_update, |all, on| all.auto_update = on),
            |server| server.auto_update == Some(true),
            |store, server, on| store.set_auto_update(on, server),
            cx,
        );
        let caption = "A server installs each new release of Motile and of its providers as it comes out, and restarts once no agent works there.";
        Some(group("auto-update", "Update Automatically", Some(caption), true, rows, cx))
    }

    /// What each server goes on with by itself: threads whose usage limit reset, and threads whose
    /// agents a restart cut off.
    fn continuing(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let servers: Vec<Server> = self
            .store
            .read(cx)
            .servers
            .iter()
            .filter(|server| server.connected() && server.can_choose_restart())
            .cloned()
            .collect();
        if servers.is_empty() {
            return Vec::new();
        }
        let limits = self.server_switches(
            "continue-limits",
            &servers,
            (|all| all.continue_after_limits, |all, on| all.continue_after_limits = on),
            |server| server.continue_settings.after_limits,
            |store, server, on| {
                let settings = ContinueSettings { after_limits: on, ..server.continue_settings };
                store.set_continue_settings(settings, server)
            },
            cx,
        );
        let restarts = self.server_switches(
            "continue-restarts",
            &servers,
            (|all| all.continue_after_restarts, |all, on| all.continue_after_restarts = on),
            |server| server.continue_settings.after_restarts,
            |store, server, on| {
                let settings = ContinueSettings { after_restarts: on, ..server.continue_settings };
                store.set_continue_settings(settings, server)
            },
            cx,
        );
        vec![
            group(
                "continue-limits",
                "Continue After Usage Limits",
                Some("A thread whose agent reached its usage limit goes on once the limit resets."),
                true,
                limits,
                cx,
            ),
            group(
                "continue-restarts",
                "Continue After Restarts",
                Some("When your server comes back from a restart, agents that were working carry on."),
                true,
                restarts,
                cx,
            ),
        ]
    }

    /// Which account of its agent each server's threads take by themselves: new threads, and threads
    /// whose account reached its usage limit.
    fn account_switching(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let servers: Vec<Server> = self
            .store
            .read(cx)
            .servers
            .iter()
            .filter(|server| server.connected() && server.keeps_account_switching())
            .cloned()
            .collect();
        if servers.is_empty() {
            return Vec::new();
        }
        let new_threads = self.server_switches(
            "pick-account",
            &servers,
            (|all| all.pick_account_for_new_threads, |all, on| all.pick_account_for_new_threads = on),
            |server| server.account_switching.new_threads,
            |store, server, on| {
                let settings = AccountSwitching { new_threads: on, ..server.account_switching };
                store.set_account_switching(settings, server)
            },
            cx,
        );
        let at_limits = self.server_switches(
            "switch-accounts",
            &servers,
            (|all| all.switch_accounts_at_limits, |all, on| all.switch_accounts_at_limits = on),
            |server| server.account_switching.at_limits,
            |store, server, on| {
                let settings = AccountSwitching { at_limits: on, ..server.account_switching };
                store.set_account_switching(settings, server)
            },
            cx,
        );
        vec![
            group(
                "pick-account",
                "Pick the Account for New Threads",
                Some("New threads start on the account with the most room."),
                true,
                new_threads,
                cx,
            ),
            group(
                "switch-accounts",
                "Switch Accounts at Usage Limits",
                Some("A thread whose account reaches its limit goes on with the account with the most room."),
                true,
                at_limits,
                cx,
            ),
        ]
    }

    /// Whether each server's agents can see and use the apps on its screen, and how that stands.
    fn computer_use(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let servers: Vec<Server> = self
            .store
            .read(cx)
            .servers
            .iter()
            .filter(|server| server.connected() && server.computer_use.is_some())
            .cloned()
            .collect();
        if servers.is_empty() {
            return None;
        }
        let mut rows = Vec::new();
        for (index, server) in servers.iter().enumerate() {
            let Some(computer_use) = &server.computer_use else { continue };
            let (store, changed) = (self.store.clone(), server.clone());
            let switch = Switch::new(("computer-use", index), computer_use.enabled).on_change(move |on, _, cx| {
                store.update(cx, |store, cx| {
                    store.set_computer_use(on, &changed);
                    cx.notify();
                })
            });
            let name = label(server.name.clone(), computer_use.problem.clone(), Some("server"), Cut::Wraps, cx);
            let row = match &computer_use.opens {
                Some(opens) => {
                    let button = self.open_settings_button(("computer-use-open", index), opens, server);
                    let controls = vec![button.into_any_element(), switch.into_any_element()];
                    row_with(vec![name], controls, row_outset(Switch::HEIGHT))
                }
                None => switch_row(vec![name], switch),
            };
            rows.push(row.into_any_element());
        }
        let on = servers.iter().filter(|server| server.computer_use.as_ref().is_some_and(|it| it.enabled)).count();
        let every: EveryServer = (|all| all.computer_use, |all, on| all.computer_use = on);
        let rows = self.fold_servers("computer-use", every, on, rows, cx);
        let caption = "Agents can see and use the apps on the server's screen.";
        Some(group("computer-use", "Computer Use", Some(caption), true, rows, cx))
    }

    /// Whether each server's agents answer the system's dialogs on its screen themselves.
    fn answering_dialogs(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let servers: Vec<Server> = self
            .store
            .read(cx)
            .servers
            .iter()
            .filter(|server| server.connected() && server.computer_use.is_some() && server.answer_dialogs.is_some())
            .cloned()
            .collect();
        if servers.is_empty() {
            return None;
        }
        let rows = self.server_switches(
            "answer-dialogs",
            &servers,
            (|all| all.answer_dialogs, |all, on| all.answer_dialogs = on),
            |server| server.answer_dialogs == Some(true),
            |store, server, on| store.set_answer_dialogs(on, server),
            cx,
        );
        let caption = "With computer use on, agents answer system dialogs themselves.";
        Some(group("answer-dialogs", "Answer System Dialogs", Some(caption), true, rows, cx))
    }

    /// Whether each server allows what agents with full access still ask for.
    fn auto_approving(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let servers = self.store.read(cx).servers.iter();
        let servers: Vec<Server> =
            servers.filter(|server| server.connected() && server.auto_approve.is_some()).cloned().collect();
        if servers.is_empty() {
            return None;
        }
        let rows = self.server_switches(
            "auto-approve",
            &servers,
            (|all| all.auto_approve, |all, on| all.auto_approve = on),
            |server| server.auto_approve == Some(true),
            |store, server, on| store.set_auto_approve(on, server),
            cx,
        );
        let caption = "Agents with full access never wait for an approval: your server allows whatever they still ask for. Questions and plans still wait for you.";
        Some(group("auto-approve", "Dangerously Auto-Approve", Some(caption), true, rows, cx))
    }

    /// The Mac servers whose agents can't read what other apps keep until their program has Full
    /// Disk Access, which macOS can't prompt for.
    fn full_disk_access(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let servers: Vec<Server> = self
            .store
            .read(cx)
            .servers
            .iter()
            .filter(|server| server.connected() && server.full_disk_access.is_some())
            .cloned()
            .collect();
        let mut rows = Vec::new();
        for (index, server) in servers.iter().enumerate() {
            let Some(notice) = &server.full_disk_access else { continue };
            let name = label(server.name.clone(), Some(notice.message.clone()), Some("server"), Cut::Wraps, cx);
            let button = self.open_settings_button(("full-disk-access-open", index), &notice.opens, server);
            rows.push(row(vec![name], vec![button.into_any_element()]).into_any_element());
            if index + 1 < servers.len() {
                rows.push(divider_on(Surface::Card, cx).into_any_element());
            }
        }
        if rows.is_empty() {
            return None;
        }
        Some(group("full-disk-access", "Full Disk Access", None, true, rows, cx))
    }

    /// Has the server open the page of System Settings that `opens` names, for whoever is at it.
    fn open_settings_button(&self, id: impl Into<ElementId>, opens: &OpenSettings, server: &Server) -> ActionButton {
        let (store, server, pane) = (self.store.clone(), server.clone(), opens.pane);
        large(id, opens.label.clone()).on_click(move |_, _, cx| {
            store.update(cx, |store, _| store.open_privacy_settings(pane, &server));
        })
    }

    /// The switch that turns a setting on for every server, those linked later too, which folds away
    /// `rows`, each server's own, of which `count` have it on. While no server can keep that one, the
    /// servers' stand alone.
    fn fold_servers(
        &self,
        id: &'static str,
        (on, set): EveryServer,
        count: usize,
        rows: Vec<AnyElement>,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let all = self.store.read(cx).all_servers;
        if !all.available {
            return divided(rows, cx);
        }
        let store = self.store.clone();
        let switch = Switch::new((id, usize::MAX), on(&all)).on_change(move |on, _, cx| {
            store.update(cx, |store, cx| {
                let mut settings = store.all_servers;
                set(&mut settings, on);
                store.set_all_servers(settings);
                cx.notify();
            });
        });
        let open = self.unfolded.contains(id);
        let value = Some(format!("{count} of {}", rows.len()));
        let name = label("All servers", None, None, Cut::Wraps, cx);
        let header = fold_row(format!("{id}-servers"), open, name, value, switch, row_outset(Switch::HEIGHT), cx)
            .on_click(cx.listener(move |page, _, _, cx| {
                if !page.unfolded.remove(id) {
                    page.unfolded.insert(id);
                }
                cx.notify();
            }));
        let mut shown = vec![header.into_any_element()];
        for row in rows.into_iter().filter(|_| open) {
            shown.push(divider_on(Surface::Card, cx).into_any_element());
            shown.push(div().pl(px(FOLD_INDENT)).child(row).into_any_element());
        }
        shown
    }

    /// A setting each server has, a switch for each under the one for every server.
    fn server_switches(
        &self,
        id: &'static str,
        servers: &[Server],
        every: EveryServer,
        on: fn(&Server) -> bool,
        change: fn(&mut Store, &Server, bool),
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let count = servers.iter().filter(|server| on(server)).count();
        let rows = self.switch_rows(id, servers, on, change, cx);
        self.fold_servers(id, every, count, rows, cx)
    }

    /// A row with a switch for each server.
    fn switch_rows(
        &self,
        id: &'static str,
        servers: &[Server],
        on: fn(&Server) -> bool,
        change: fn(&mut Store, &Server, bool),
        cx: &App,
    ) -> Vec<AnyElement> {
        let row = |(index, server): (usize, &Server)| {
            let (store, changed) = (self.store.clone(), server.clone());
            let switch = Switch::new((id, index), on(server)).on_change(move |on, _, cx| {
                store.update(cx, |store, cx| {
                    change(store, &changed, on);
                    cx.notify();
                })
            });
            switch_row(vec![server_label(server, cx)], switch).into_any_element()
        };
        servers.iter().enumerate().map(row).collect()
    }

    /// Each server's agents under its name, a card for each agent: its version and update, and
    /// the accounts it works with.
    fn agents(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let servers: Vec<Server> = self.store.read(cx).live_servers().cloned().collect();
        if servers.is_empty() {
            return vec![note(
                "Your providers and their accounts are set on each of your servers, once you have one.",
                cx,
            )];
        }
        let servers = servers
            .iter()
            .enumerate()
            .map(|(index, server)| div().flex().flex_col().gap(px(8.)).children(self.agents_of(index, server, cx)));
        let cards = vec![div().flex().flex_col().gap(px(24.)).children(servers).into_any_element()];
        let caption = "New threads sign in with each provider's default account. Running threads keep the version they started with.";
        vec![group("agent-accounts", "Providers", Some(caption), false, cards, cx)]
    }

    fn agents_of(&self, index: usize, server: &Server, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let c = colors(cx);
        let unavailable = accounts_unavailable(server);
        let name = div()
            .flex()
            .items_center()
            .gap(px(8.))
            .text_color(c.foreground)
            .child(icons::symbol("server", IconSize::Md))
            .child(div().text_size(TextSize::Sm).font_weight(FontWeight::MEDIUM).child(server.name.clone()))
            .into_any_element();
        let behind = server.agents_behind();
        let update_all = (behind.len() > 1).then(|| {
            let agents: Vec<Agent> =
                behind.iter().filter(|release| !release.updating()).map(|release| release.agent).collect();
            let (store, updated) = (self.store.clone(), server.clone());
            large(("update-all-agents", index), "Update All")
                .help(server.agents_behind_text())
                .pending(behind.iter().all(|release| release.updating()))
                .pending_title("Updating")
                .disabled(!server.connected())
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        for agent in &agents {
                            store.update_agent(*agent, &updated);
                        }
                        cx.notify();
                    })
                })
        });
        let reason = unavailable
            .clone()
            .map(|reason| div().text_size(TextSize::Xs).text_color(c.muted_foreground).child(reason));
        let heading = div()
            .px(px(4.))
            .min_h(px(ControlSize::Large.height()))
            .flex()
            .items_center()
            .justify_between()
            .gap(px(12.))
            .child(name)
            .child(div().flex().items_center().gap(px(8.)).children(update_all).children(reason));
        let last = server.agent_releases.len().saturating_sub(1);
        let mut cards = Vec::new();
        for (place, release) in server.agent_releases.iter().enumerate() {
            let key = index * 10 + place;
            let takes_accounts = unavailable.is_none() && release.version.is_some();
            let mut rows = vec![self.agent_row(key, release, server, takes_accounts, cx)];
            if takes_accounts {
                rows.extend(self.account_rows(key, release.agent, server, cx));
            }
            cards.push(stacked_card(div().flex().flex_col(), place == 0, place == last, cx).children(rows));
        }
        let stack = div().flex().flex_col().gap(px(CARD_STACK_GAP)).children(cards);
        vec![heading.into_any_element(), stack.into_any_element()]
    }

    /// An agent's accounts under its row, each starting where the agent's name does.
    fn account_rows(&self, key: usize, agent: Agent, server: &Server, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let nested = INSET + AGENT_ICON.side() + ROW_GAP;
        let accounts = server.agent_accounts.iter().filter(|account| account.agent == agent && account.pin.is_none());
        let mut rows = Vec::new();
        for (number, account) in accounts.enumerate() {
            let line_inset = if number == 0 { 0. } else { nested };
            rows.push(divider_on(Surface::Card, cx).ml(px(line_inset)).w_auto().into_any_element());
            let place = target(account_target(&server.id, &account.id));
            let account = self.account_row(key * 1000 + number, account, server, cx);
            rows.push(div().relative().child(place).pl(px(nested - INSET)).child(account).into_any_element());
        }
        rows
    }

    /// The agent's version, what updates or installs it, and what adds an account to it.
    fn agent_row(
        &self,
        key: usize,
        release: &AgentRelease,
        server: &Server,
        takes_accounts: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let c = colors(cx);
        let icon = match release.version {
            Some(_) => logos::agent_icon(release.agent, AGENT_ICON, cx),
            None => logos::muted_agent_icon(release.agent, AGENT_ICON, cx),
        };
        let failure = release.failure().map(|failure| {
            let output = div()
                .id(("agent-failure", key))
                .text_size(TextSize::Xs)
                .font_family(theme::mono_font())
                .text_color(c.muted_foreground)
                .line_clamp(3)
                .child(failure.to_string())
                .tooltip(tooltip(failure.to_string()));
            let copy = release.update_command.clone().map(|command| {
                let copied = command.clone();
                ActionButton::new(("copy-agent-command", key), "Copy Command")
                    .symbol("copy")
                    .help(command)
                    .ghost()
                    .small()
                    .inline()
                    .surface(Surface::Card)
                    .on_click(move |_, _, cx| cx.write_to_clipboard(ClipboardItem::new_string(copied.clone())))
            });
            div().flex().flex_col().items_start().gap(px(2.)).child(output).children(copy).into_any_element()
        });
        let label = chipped_label(
            agent_name(release.agent).to_string(),
            Some(release.settings_description()),
            None,
            release.failure_warning(),
            failure,
            cx,
        );
        let action = release.action_title().map(|title| {
            let (store, updated, agent) = (self.store.clone(), server.clone(), release.agent);
            large(("agent-update", key), title)
                .when_some(release.action_help(), |button, help| button.help(help))
                .pending(release.updating())
                .pending_title(release.pending_title())
                .disabled(!server.connected())
                .margin(beside(0., if takes_accounts { HALF_GAP } else { 0. }))
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        store.update_agent(agent, &updated);
                        cx.notify();
                    })
                })
        });
        let add = takes_accounts.then(|| {
            let add = self.edit_account(server, new_account(release.agent), false, cx);
            let help = format!("Add an account to {}", agent_name(release.agent));
            ActionButton::icon(("add-account", key), "plus", help)
                .size(ControlSize::Large)
                .surface(Surface::Card)
                .margin(beside(if action.is_some() { HALF_GAP } else { 0. }, 0.))
                .on_click(move |_, window, cx| add(window, cx))
        });
        let trailing = div().flex().items_center().children(action).children(add).into_any_element();
        row(vec![icon, label], vec![trailing]).into_any_element()
    }

    /// An account of an agent, under the agent's row.
    fn account_row(&self, key: usize, account: &AgentAccount, server: &Server, cx: &mut Context<Self>) -> AnyElement {
        let page = cx.weak_entity();
        let edit = self.edit_account(server, account.clone(), false, cx);
        let sign_in_label = account.sign_in_label();
        let start_sign_in = self.edit_account(server, account.clone(), true, cx);
        let sign_in = sign_in_label.filter(|_| account.needs_sign_in()).map(|label| {
            let start = start_sign_in.clone();
            large(("account-sign-in", key), label).on_click(move |_, window, cx| start(window, cx))
        });
        let is_default = server.is_default_account(account);
        let make_default = (!is_default).then(|| self.make_default(server, account));
        let remove = Self::ask_removal(&page, Removal::Account(Box::new((account.clone(), server.clone()))));
        let editable = !account.gateway;
        let menu = (editable || make_default.is_some()).then(|| {
            more(("account-menu", key), "What to do with the account", move |_, _| {
                let (edit, remove, start_sign_in) = (edit.clone(), remove.clone(), start_sign_in.clone());
                Menu::new()
                    .when_some(sign_in_label, |menu, label| {
                        menu.symbol_item(label, "circle-user", move |window, cx| start_sign_in(window, cx))
                    })
                    .when(editable, |menu| menu.symbol_item("Edit", "pencil", move |window, cx| edit(window, cx)))
                    .when_some(make_default.clone(), |menu, make_default| {
                        menu.symbol_item("Make Default", "circle-check", move |window, cx| make_default(window, cx))
                    })
                    .when(editable, |menu| {
                        menu.separator().symbol_item("Remove Account", "trash-2", move |window, cx| remove(window, cx))
                    })
            })
        });
        // An account named Default doesn't say it again.
        let mark = (is_default && account.name != "Default").then_some("Default");
        let description = account.settings_description();
        let title = if account.gateway { "Gateway".to_string() } else { account.name.clone() };
        let title = found_title(&account_target(&server.id, &account.id), title, cx);
        let label = chipped_label(title, description, mark, account.sign_in_warning(), None, cx);
        let leading = vec![label];
        let trailing = match (sign_in, menu) {
            (Some(sign_in), Some(menu)) => div()
                .flex()
                .items_center()
                .child(sign_in.margin(beside(0., HALF_GAP)))
                .child(menu.margin(beside(HALF_GAP, 0.)))
                .into_any_element(),
            (Some(sign_in), None) => sign_in.into_any_element(),
            (None, Some(menu)) => menu.into_any_element(),
            (None, None) => div().into_any_element(),
        };
        row(leading, vec![trailing]).into_any_element()
    }

    fn make_default(&self, server: &Server, account: &AgentAccount) -> Run {
        let (store, server, account) = (self.store.clone(), server.clone(), account.clone());
        Rc::new(move |_, cx| store.update(cx, |store, _| store.make_agent_account_default(&account, &server)))
    }

    /// Opens the sheet that adds or changes the account on the server.
    fn edit_account(&self, server: &Server, account: AgentAccount, signs_in: bool, cx: &mut Context<Self>) -> Run {
        let (page, store, server) = (cx.weak_entity(), self.store.clone(), server.clone());
        Rc::new(move |window, cx| {
            let (store, server, account) = (store.clone(), server.clone(), account.clone());
            let _ = page.update(cx, |page, cx| {
                let closing = cx.weak_entity();
                page.account =
                    Some(cx.new(|cx| AccountSheet::new(store, server, account, signs_in, closing, window, cx)));
                cx.notify();
            });
        })
    }

    pub fn close_account_sheet(&mut self, cx: &mut Context<Self>) {
        self.account = None;
        cx.notify();
    }

    fn projects(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let query = self.project_query.read(cx).value().to_lowercase();
        let words: Vec<&str> = query.split_whitespace().collect();
        let store = self.store.read(cx);
        let projects: Vec<Project> = store
            .projects
            .iter()
            .filter(|project| store.is_live(project) && matches_words(project, &words))
            .cloned()
            .collect();
        let no_servers = !store.has_live_servers();
        let page = cx.weak_entity();
        let mut rows = Vec::new();
        for (index, project) in projects.iter().enumerate() {
            let names_setup =
                self.store.read(cx).server(Some(&project.server_id)).map_or(0, |server| server.protocol_version) >= 6;
            let (store, setup_page, chosen) = (self.store.clone(), page.clone(), project.clone());
            let remove = Self::ask_removal(&page, Removal::Project(Box::new(project.clone())));
            let menu = more(("project-menu", index), format!("What to do with {}", project.name), move |_, _| {
                let (store, icon_project) = (store.clone(), chosen.id.clone());
                let (setup_page, setup_project) = (setup_page.clone(), chosen.clone());
                let (words_page, words_project) = (setup_page.clone(), chosen.clone());
                let remove = remove.clone();
                Menu::new()
                    .symbol_item("Choose Icon", "image", move |_, cx| {
                        store.update(cx, |store, cx| {
                            store.open_panel(PanelPage::Icon(icon_project.clone()));
                            cx.notify();
                        })
                    })
                    .when(names_setup, |menu| {
                        menu.symbol_item("Worktree Setup", "square-terminal", move |window, cx| {
                            let project = setup_project.clone();
                            let _ = setup_page.update(cx, |page, cx| page.open_setup(project, window, cx));
                        })
                    })
                    .symbol_item("Dictation Dictionary", "mic", move |window, cx| {
                        let project = words_project.clone();
                        let _ = words_page.update(cx, |page, cx| page.open_project_words(project, window, cx));
                    })
                    .separator()
                    .symbol_item("Remove Project", "trash-2", move |window, cx| remove(window, cx))
            });
            let leading = vec![
                logos::project_icon(Some(project), IconSize::Md, cx),
                label(project.name.clone(), Some(project.path.clone()), None, Cut::Start, cx),
            ];
            if index > 0 {
                rows.push(divider_on(Surface::Card, cx).into_any_element());
            }
            rows.push(row(leading, vec![menu.into_any_element()]).into_any_element());
        }
        let store = self.store.clone();
        let add =
            ActionButton::new("add-project", "Add Project").symbol("plus").outline().disabled(no_servers).on_click(
                move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        store.close_settings();
                        store.add_project();
                        cx.notify();
                    })
                },
            );
        let controls = div()
            .flex()
            .items_center()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .mr(px(8.))
                    .child(InputField::new(&self.project_query).icon("search").clearable(true)),
            )
            .child(add)
            .into_any_element();
        let mut parts = vec![controls];
        if !rows.is_empty() {
            parts.push(card_default(div().flex().flex_col(), cx).children(rows).into_any_element());
        } else if !words.is_empty() {
            parts.push(note("No projects found", cx));
        }
        vec![group("projects", "Projects", None, false, parts, cx)]
    }

    fn open_setup(&mut self, project: Project, window: &mut Window, cx: &mut Context<Self>) {
        let (store, page) = (self.store.clone(), cx.weak_entity());
        self.setup = Some(cx.new(|cx| SetupSheet::new(store, page, project, window, cx)));
        cx.notify();
    }

    fn open_project_words(&mut self, project: Project, window: &mut Window, cx: &mut Context<Self>) {
        let (store, page) = (self.store.clone(), cx.weak_entity());
        self.project_words = Some(cx.new(|cx| ProjectWordsSheet::new(store, page, project, window, cx)));
        cx.notify();
    }

    pub fn close_project_words(&mut self, cx: &mut Context<Self>) {
        self.project_words = None;
        cx.notify();
    }

    /// The models that write thread titles, branch names, commit messages and pull requests and
    /// clean up dictations, with their efforts, and how branches are named, by server.
    fn text_generation(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let servers: Vec<Server> =
            self.store.read(cx).servers.iter().filter(|server| writes_text(server)).cloned().collect();
        if servers.is_empty() {
            let text = "The model that writes thread titles, branch names, commit messages and pull requests is set on each of your servers, once one is connected.";
            return vec![note(text, cx)];
        }
        let all: Vec<&Server> = servers.iter().collect();
        let mut groups = vec![self.writer_group(WriterPurpose::Text, &all, cx)];
        let dictating: Vec<&Server> = servers.iter().filter(|server| server.picks_writers).collect();
        if !dictating.is_empty() {
            groups.push(self.writer_group(WriterPurpose::Dictation, &dictating, cx));
        }
        let asking: Vec<&Server> = servers.iter().filter(|server| server.answers_panel()).collect();
        if !asking.is_empty() {
            groups.push(self.writer_group(WriterPurpose::Ask, &asking, cx));
        }
        let naming: Vec<&Server> = servers.iter().filter(|server| names_branches(server)).collect();
        if naming.is_empty() {
            return groups;
        }
        let mut rows = Vec::new();
        for (index, server) in naming.iter().enumerate() {
            if let Some(editor) = self.branch_editors.get(&server.id) {
                let label = (naming.len() > 1)
                    .then(|| div().px(px(BRANCH_LABEL_INSET)).pb(px(4.)).child(server_label(server, cx)));
                let block = div().p(px(INSET)).flex().flex_col().gap(px(6.)).children(label).child(editor.clone());
                rows.push(block.into_any_element());
            }
            if index + 1 < naming.len() {
                rows.push(divider_on(Surface::Card, cx).into_any_element());
            }
        }
        let caption = "How the writer is told to name the branches it makes";
        groups.push(group("branch-names", "Branch Names", Some(caption), true, rows, cx));
        groups
    }

    fn writer_group(&self, purpose: WriterPurpose, servers: &[&Server], cx: &mut Context<Self>) -> AnyElement {
        let mut rows = Vec::new();
        for (index, server) in servers.iter().enumerate() {
            let menus = writer_menus(&self.store, purpose, server, index);
            rows.push(row(vec![server_label(server, cx)], menus).into_any_element());
            if index + 1 < servers.len() {
                rows.push(divider_on(Surface::Card, cx).into_any_element());
            }
        }
        let (id, title, caption) = match purpose {
            WriterPurpose::Text => (
                "text-model",
                "Model",
                "The model that writes thread titles, branch names, commit messages and pull requests",
            ),
            WriterPurpose::Dictation => {
                ("dictation-model", "Dictation Cleanup", "The model that cleans up what you dictate")
            }
            WriterPurpose::Ask => ("ask-model", "Ask AI", "The model that reads what you ask in the command panel"),
        };
        group(id, title, Some(caption), true, rows, cx)
    }

    /// What each server does with pull requests by itself.
    fn pull_requests(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let servers: Vec<Server> = self
            .store
            .read(cx)
            .servers
            .iter()
            .filter(|server| server.connected() && server.protocol_version >= 9)
            .cloned()
            .collect();
        if servers.is_empty() {
            let text = "What your servers do once a thread's pull request merges is set on each of them, once one is connected.";
            return vec![note(text, cx)];
        }
        let merged = self.switch_rows(
            "done-on-merge",
            &servers,
            |server| server.pull_request_settings.done_on_merge,
            |store, server, on| {
                let settings = PullRequestSettings { done_on_merge: on, ..server.pull_request_settings };
                store.set_pull_request_settings(settings, server)
            },
            cx,
        );
        let mut worktrees = Vec::new();
        for (index, server) in servers.iter().enumerate() {
            let chosen = cleanup_title(server.pull_request_settings.clean_merged_worktrees);
            let (store, menu_server) = (self.store.clone(), server.clone());
            let menu = ActionMenu::new(("clean-merged-worktrees", index), chosen, move |_, _| {
                menu_server.worktree_cleanups().iter().fold(Menu::new(), |menu, &cleanup| {
                    let (store, server) = (store.clone(), menu_server.clone());
                    menu.item(cleanup_title(cleanup), move |_, cx| {
                        let settings =
                            PullRequestSettings { clean_merged_worktrees: cleanup, ..server.pull_request_settings };
                        store.update(cx, |store, _| store.set_pull_request_settings(settings, &server))
                    })
                })
            })
            .button(outline);
            worktrees.push(row(vec![server_label(server, cx)], vec![menu.into_any_element()]).into_any_element());
            if index + 1 < servers.len() {
                worktrees.push(divider_on(Surface::Card, cx).into_any_element());
            }
        }
        let mut groups = vec![
            group("merged", "Archive the Thread After Merge or Close", None, true, divided(merged, cx), cx),
            group("worktrees", "Clean Up Worktree After Merge", None, true, worktrees, cx),
        ];
        let pulling: Vec<Server> = servers.into_iter().filter(Server::pulls_default_branch).collect();
        if !pulling.is_empty() {
            let rows = self.switch_rows(
                "pull-default-branch",
                &pulling,
                |server| server.pull_request_settings.pull_default_branch,
                |store, server, on| {
                    let settings = PullRequestSettings { pull_default_branch: on, ..server.pull_request_settings };
                    store.set_pull_request_settings(settings, server)
                },
                cx,
            );
            groups.push(group(
                "pull",
                "Automatically Pull",
                Some(PULL_DEFAULT_BRANCH_CAPTION),
                true,
                divided(rows, cx),
                cx,
            ));
        }
        groups
    }

    fn agent_gateway(&mut self, cx: &mut Context<Self>) -> Entity<AgentGatewayPage> {
        let store = self.store.clone();
        self.agent_gateway.get_or_insert_with(|| cx.new(|cx| AgentGatewayPage::new(store, cx))).clone()
    }

    fn mcp_gateway(&mut self, cx: &mut Context<Self>) -> Entity<McpGatewayPage> {
        let store = self.store.clone();
        self.mcp_gateway.get_or_insert_with(|| cx.new(|cx| McpGatewayPage::new(store, cx))).clone()
    }

    fn voice(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<VoicePage> {
        let (store, page) = (self.store.clone(), cx.weak_entity());
        self.voice.get_or_insert_with(|| cx.new(|cx| VoicePage::new(store, page, window, cx))).clone()
    }

    pub fn open_voice_key_sheet(
        &mut self,
        provider: String,
        servers: Vec<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (store, page) = (self.store.clone(), cx.weak_entity());
        self.voice_key = Some(cx.new(|cx| VoiceKeySheet::new(store, page, provider, servers, window, cx)));
        cx.notify();
    }

    pub fn close_voice_key_sheet(&mut self, cx: &mut Context<Self>) {
        self.voice_key = None;
        cx.notify();
    }

    fn keybindings(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<KeybindingsPage> {
        let store = self.store.clone();
        self.keybindings.get_or_insert_with(|| cx.new(|cx| KeybindingsPage::new(store, window, cx))).clone()
    }

    /// Each integration's switch.
    fn integrations(&self, cx: &mut Context<Self>) -> Vec<AnyElement> {
        let mut rows = Vec::new();
        for (index, integration) in Integration::ALL.into_iter().enumerate() {
            let on = self.store.read(cx).is_on(integration);
            let store = self.store.clone();
            let switch = Switch::new(("integration", index), on).on_change(move |on, _, cx| {
                store.update(cx, |store, cx| {
                    store.set_integration(integration, on);
                    cx.notify();
                })
            });
            let leading = div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(LOGO_GAP))
                .child(integration_logo(integration, cx))
                .child(found_label(
                    &format!("integration-{}", integration.id()),
                    integration.title(),
                    Some(integration.summary().into()),
                    cx,
                ))
                .into_any_element();
            rows.push(
                div()
                    .relative()
                    .child(target(format!("integration-{}", integration.id())))
                    .child(switch_row(vec![leading], switch))
                    .into_any_element(),
            );
            if index + 1 < Integration::ALL.len() {
                rows.push(divider_on(Surface::Card, cx).into_any_element());
            }
        }
        let caption = "Each one that is on has a tab in the right panel.";
        vec![group("integrations", "Issue Trackers", Some(caption), true, rows, cx)]
    }

    /// Scrolls the target a search picked to the middle of the page, once the page has been drawn
    /// with it.
    fn scroll_to(&self, target: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.on_next_frame(window, move |page, _, cx| {
            let Some(bounds) = Targets::bounds(&target, cx) else { return };
            let scroll = &page.scroll;
            let (viewport, offset) = (scroll.bounds(), scroll.offset());
            let moved = viewport.center().y - bounds.center().y;
            let goal = (offset.y + moved).clamp(-scroll.max_offset().y, px(0.));
            page.scrolling = Some(Tween::new(f32::from(offset.y), f32::from(goal), SPRING).curve(spring));
            cx.notify();
        });
    }

    /// Moves the page on toward what a search picked, for this frame.
    fn step_scrolling(&mut self, window: &mut Window) {
        let Some(tween) = self.scrolling else { return };
        let offset = self.scroll.offset();
        self.scroll.set_offset(point(offset.x, px(tween.value())));
        if tween.moving() {
            window.request_animation_frame();
        } else {
            self.scrolling = None;
        }
    }

    fn removal_confirmation(&self, window: &mut Window, cx: &mut Context<Self>) -> Option<impl IntoElement + use<>> {
        let (removal, leaving) = presented("removal", self.removal.clone(), window, cx)?;
        let message = removal.message(self.store.read(cx));
        let store = self.store.clone();
        let shown = Confirmation::new(removal.title()).message(message).answer(
            Answer::new(removal.answer(), move |_, cx| {
                store.update(cx, |store, cx| {
                    removal.run(store);
                    cx.notify();
                })
            })
            .danger(),
        );
        let page = cx.weak_entity();
        Some(
            confirmation(
                "removal",
                shown,
                move |_, cx| {
                    let _ = page.update(cx, |page, cx| {
                        page.removal = None;
                        cx.notify();
                    });
                },
                cx,
            )
            .leaving(leaving),
        )
    }
}

impl Render for SettingsPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let section = self.store.read(cx).settings.section.unwrap_or_default();
        if section != SettingsSection::Keyboard {
            self.keybindings = None;
        }
        match section {
            SettingsSection::Servers if self.links.is_none() => {
                let store = self.store.clone();
                self.links = Some(cx.new(|cx| LinksCanvas::new(store, cx)));
            }
            SettingsSection::Servers => {}
            _ => self.links = None,
        }
        Targets::clear(cx);
        Lit::show(self.store.read(cx).settings.lit.clone(), cx);
        let groups = match section {
            SettingsSection::General => self.general(cx),
            SettingsSection::Notifications => self.notifications(cx),
            SettingsSection::Voice => vec![self.voice(window, cx).into_any_element()],
            SettingsSection::Keyboard => Vec::new(),
            SettingsSection::Servers => self.servers(cx),
            SettingsSection::Accounts => self.agents(cx),
            SettingsSection::Projects => self.projects(cx),
            SettingsSection::TextGeneration => self.text_generation(cx),
            SettingsSection::PullRequests => self.pull_requests(cx),
            SettingsSection::Integrations => self.integrations(cx),
            SettingsSection::AgentGateway => vec![self.agent_gateway(cx).into_any_element()],
            SettingsSection::McpGateway => Vec::new(),
        };
        let keybindings = (section == SettingsSection::Keyboard).then(|| self.keybindings(window, cx));
        let mcp_gateway = (section == SettingsSection::McpGateway).then(|| self.mcp_gateway(cx));
        if let Some(target) = self.store.read(cx).settings.target.clone() {
            self.store.update(cx, |store, _| store.settings.target = None);
            match (&keybindings, &mcp_gateway) {
                (Some(keybindings), _) => keybindings.update(cx, |page, _| page.reveal(target)),
                (_, Some(mcp_gateway)) => mcp_gateway.update(cx, |page, _| page.reveal(target)),
                _ => self.scroll_to(target, window, cx),
            }
        }
        self.step_scrolling(window);
        let removal = self.removal_confirmation(window, cx);
        let setup = present_sheet("setup", self.setup.clone(), |sheet, leaving| sheet.leaving = leaving, window, cx);
        let project_words = present_sheet(
            "project-words",
            self.project_words.clone(),
            |sheet, leaving| sheet.leaving = leaving,
            window,
            cx,
        );
        let account =
            present_sheet("agent-account", self.account.clone(), |sheet, leaving| sheet.leaving = leaving, window, cx);
        let backup = present_sheet("backup", self.backup.clone(), |sheet, leaving| sheet.leaving = leaving, window, cx);
        let relay = present_sheet("relay", self.relay.clone(), |sheet, leaving| sheet.leaving = leaving, window, cx);
        let voice_key =
            present_sheet("voice-key", self.voice_key.clone(), |sheet, leaving| sheet.leaving = leaving, window, cx);
        let server_icon = present_sheet(
            "server-icon",
            self.server_icon.clone(),
            |sheet, leaving| sheet.leaving = leaving,
            window,
            cx,
        );
        div()
            .size_full()
            .pt(px(theme::TOP_BAR))
            .relative()
            .child(match (keybindings, mcp_gateway) {
                // Their own lists, which lay out only the rows on screen.
                (Some(keybindings), _) => div().size_full().child(keybindings).into_any_element(),
                (_, Some(mcp_gateway)) => div().size_full().child(mcp_gateway).into_any_element(),
                _ => div()
                    .id("settings-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .on_scroll_wheel(cx.listener(|page, _, _, _| page.scrolling = None))
                    .child(
                        column(div().flex().flex_col().gap(px(GROUP_GAP)).children(groups))
                            .pt(px(PAGE_PADDING))
                            .pb(px(END_ROOM)),
                    )
                    .into_any_element(),
            })
            .child(top_fade(c.background))
            .children(setup)
            .children(project_words)
            .children(account)
            .children(backup)
            .children(relay)
            .children(voice_key)
            .children(server_icon)
            .children(removal)
    }
}

/// The page fading in under the top bar.
pub fn top_fade(background: Hsla) -> Div {
    div().absolute().top(px(theme::TOP_BAR)).left_0().right_0().h(px(FADE)).bg(linear_gradient(
        180.,
        linear_color_stop(background, 0.),
        linear_color_stop(background.opacity(0.), 1.),
    ))
}

/// What a sign-in names a server's account's row by.
fn account_target(server_id: &str, account_id: &str) -> String {
    format!("account/{server_id}/{account_id}")
}

/// An integration's logo on a tile of its own, as an app's icon sits.
fn integration_logo(integration: Integration, cx: &App) -> AnyElement {
    let c = colors(cx);
    div()
        .size(px(LOGO_TILE))
        .flex_shrink_0()
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(Radius::MD))
        .bg(Surface::Card.layer(Layer::Box, c))
        .border_1()
        .border_color(Surface::Card.border(c))
        .text_color(c.foreground)
        .child(icons::symbol(integration.symbol(), IconSize::Xl))
        .into_any_element()
}

/// A settings control: outline, large, on the card.
fn mode_label(mode: Mode) -> &'static str {
    match mode {
        Mode::Off => "Off",
        Mode::Notifications => "Notifications Only",
        Mode::Sound => "Sound Only",
        Mode::NotificationsAndSound => "Notifications with Sound",
    }
}

fn cleanup_title(cleanup: WorktreeCleanup) -> &'static str {
    match cleanup {
        WorktreeCleanup::Off => "Off",
        WorktreeCleanup::BuildFiles => "Build Files Only",
        WorktreeCleanup::Delete => "Whole Worktree",
    }
}

/// Whether the server is always on or sometimes on, for the whole account.
fn availability(store: &Entity<Store>, index: usize, server: &Server) -> ActionMenu {
    let (store, server) = (store.clone(), server.clone());
    ActionMenu::new(("server-availability", index), server.availability_label(), move |_, _| {
        let choose = |sometimes_off: bool| {
            let (store, server) = (store.clone(), server.clone());
            move |_: &mut Window, cx: &mut App| {
                store.update(cx, |store, _| store.set_sometimes_off(sometimes_off, &server))
            }
        };
        Menu::new().item("Always On", choose(false)).item("Sometimes On", choose(true))
    })
    .button(|button| outline(button).help(Server::AVAILABILITY_CAPTION))
}

/// The writer's model, then its effort, which waits for a model to be picked.
fn writer_menus(store: &Entity<Store>, purpose: WriterPurpose, server: &Server, index: usize) -> Vec<AnyElement> {
    let (model_id, effort_id) = match purpose {
        WriterPurpose::Text => ("text-model", "text-effort"),
        WriterPurpose::Dictation => ("dictation-model", "dictation-effort"),
        WriterPurpose::Ask => ("ask-model", "ask-effort"),
    };
    let pick = server.writer(purpose).clone();
    let set = {
        let (store, id) = (store.clone(), server.id.clone());
        move |model: Option<String>, effort: Option<String>, cx: &mut App| {
            store.update(cx, |store, _| store.set_writer(purpose, model, effort, &id))
        }
    };
    let models: Vec<(String, String)> =
        server.writer_models().into_iter().map(|model| (model.id.clone(), model.name_with_provider())).collect();
    let (menu_set, menu_effort) = (set.clone(), pick.effort.clone());
    let model_menu = ActionMenu::new((model_id, index), server.writer_model_name(purpose), move |_, _| {
        let automatic = {
            let set = menu_set.clone();
            move |_: &mut Window, cx: &mut App| set(None, None, cx)
        };
        models.iter().fold(Menu::new().item("Automatic", automatic), |menu, (id, name)| {
            let (set, model, effort) = (menu_set.clone(), id.clone(), menu_effort.clone());
            menu.item(name.clone(), move |_, cx| set(Some(model.clone()), effort.clone(), cx))
        })
    })
    .button(outline);
    let mut menus = vec![model_menu.into_any_element()];
    if !server.picks_writers {
        return menus;
    }
    let effort = server.writer_effort(purpose).to_string();
    let efforts = server.writer_efforts(purpose);
    let automatic = pick.model.is_none();
    let effort_menu = ActionMenu::new((effort_id, index), writer_effort_label(&effort), move |_, _| {
        efforts.iter().fold(Menu::new(), |menu, option| {
            let (set, model) = (set.clone(), pick.model.clone());
            let chosen = (!option.is_empty()).then(|| option.clone());
            menu.symbol_item(writer_effort_label(option), effort_symbol(option), move |_, cx| {
                set(model.clone(), chosen.clone(), cx)
            })
        })
    })
    .button(|button| {
        let button = outline(button).disabled(automatic);
        match effort.is_empty() {
            true => button,
            false => button.symbol(effort_symbol(&effort)),
        }
    });
    menus.push(effort_menu.into_any_element());
    menus
}

fn writer_effort_label(effort: &str) -> String {
    match effort {
        "" => "Automatic".into(),
        effort => effort_label(effort),
    }
}

fn outline(button: ActionButton) -> ActionButton {
    button.variant(Variant::Outline).size(ControlSize::Large).surface(Surface::Card)
}

fn large(id: impl Into<ElementId>, title: impl Into<SharedString>) -> ActionButton {
    outline(ActionButton::new(id, title))
}

/// The button above a list's card that adds to it.
fn add_button(id: impl Into<ElementId>, title: impl Into<SharedString>) -> ActionButton {
    ActionButton::new(id, title).symbol("plus").variant(Variant::Outline).size(ControlSize::Large)
}

/// Whether every word of a search is found in the project's name or path.
fn matches_words(project: &Project, words: &[&str]) -> bool {
    let text = format!("{} {}", project.name, project.path).to_lowercase();
    words.iter().all(|word| text.contains(word))
}

/// A server that is connected and new enough to be told which model writes its text.
fn writes_text(server: &Server) -> bool {
    server.state == State::Connected && server.protocol_version >= 4
}

fn names_branches(server: &Server) -> bool {
    writes_text(server) && server.protocol_version >= 6
}

fn state_label(server: &Server) -> String {
    match server.state {
        State::Connected => "Connected".into(),
        State::Connecting => "Connecting".into(),
        State::Disconnected => "Offline".into(),
        State::Refused => format!("This server no longer accepts {}", crate::models::THIS_DEVICE),
        State::Off => server.off_label(),
        State::ClientOutdated => "Update the app to connect".into(),
        State::ServerOutdated => "Update it to connect".into(),
    }
}

/// The line under a server that says whether it has every thread of the others. Always one line,
/// so the rows around it never move.
fn sync_line(sync: &SyncView, cx: &App) -> AnyElement {
    const SIZE: TextSize = TextSize::Xs;
    let symbol_size = IconSize::text(SIZE);
    let c = colors(cx);
    let symbol = match sync.state {
        SyncState::Synced => div().text_color(c.success).child(icons::symbol("check", symbol_size)).into_any_element(),
        SyncState::Copying => Spinner::new(symbol_size).render(cx).into_any_element(),
        SyncState::Failed => {
            div().text_color(c.warning).child(icons::symbol("triangle-alert", symbol_size)).into_any_element()
        }
        SyncState::Waiting | SyncState::Off => icons::symbol("circle-dashed", symbol_size).into_any_element(),
    };
    let line = div()
        .flex()
        .items_center()
        .gap(px(5.))
        .text_size(SIZE)
        .text_color(c.muted_foreground)
        .child(div().flex_shrink_0().flex().child(symbol))
        .child(div().min_w_0().whitespace_nowrap().overflow_hidden().text_ellipsis().child(models::sync_line(sync)));
    match &sync.error {
        Some(error) => line.id("sync-line").tooltip(tooltip(error.clone())).into_any_element(),
        None => line.into_any_element(),
    }
}

/// A server in the list: its name with its state, what its machine has and runs, and how its copies
/// of the other servers' threads stand.
/// The room a server's row has above and below beyond a settings row's own.
const SERVER_ROW_PADDING: f32 = 2.;

fn server_summary(server: &Server, cx: &App) -> AnyElement {
    let c = colors(cx);
    let dot = if server.deleting { c.muted_foreground } else { server.state_tint(c).unwrap_or(c.success) };
    let status = Chip::new(server.status_label()).dot(dot).compact(true).surface(Surface::Card);
    let title = div()
        .min_h(px(Chip::COMPACT_HEIGHT))
        .flex()
        .items_center()
        .gap(px(6.))
        .child(
            div()
                .min_w_0()
                .text_size(TextSize::Sm)
                .font_weight(FontWeight::MEDIUM)
                .whitespace_nowrap()
                .overflow_hidden()
                .text_ellipsis()
                .child(server.name.clone()),
        )
        .child(div().flex_shrink_0().child(status));
    let refused = (server.state == State::Refused).then(|| {
        div()
            .text_size(TextSize::Xs)
            .text_color(c.muted_foreground)
            .child(format!("It no longer accepts {}", crate::models::THIS_DEVICE))
    });
    let incompatible = server
        .error
        .clone()
        .filter(|_| server.is_incompatible())
        .map(|error| div().text_size(TextSize::Xs).text_color(c.muted_foreground).child(error));
    let machine = server.machine.as_ref().map(|machine| {
        let mark = |symbol| icons::symbol(symbol, FACT_MARK).text_color(c.muted_foreground);
        let os = machine.mark.map_or("monitor", crate::sidebar::mark_symbol);
        facts(vec![
            fact(mark(os), machine.os.clone(), None, cx),
            fact(mark("cpu"), machine.cores.clone(), None, cx),
            fact(mark("memory-stick"), machine.memory.clone(), None, cx),
        ])
    });
    let programs = server.known.then(|| {
        let motile = logos::motile_mark(FACT_MARK, cx).text_color(c.muted_foreground);
        let id = |name: &str| SharedString::from(format!("server-{name}-{}", server.id));
        let version = (id("motile"), format!("Motile {}", server.version));
        let agents = models::AGENTS.into_iter().filter_map(|agent| {
            let version = server.agents.get(&agent)?;
            let help = (id(agent_name(agent)), format!("{} {version}", agent_name(agent)));
            Some(fact(logos::agent_icon(agent, FACT_MARK, cx), version.clone(), Some(help), cx))
        });
        facts(std::iter::once(fact(motile, server.version.clone(), Some(version), cx)).chain(agents).collect())
    });
    let icon = div()
        .flex_shrink_0()
        .h(px(Chip::COMPACT_HEIGHT))
        .flex()
        .items_center()
        .text_color(c.muted_foreground)
        .child(icons::symbol(server.icon, IconSize::Md));
    div()
        .flex_1()
        .min_w_0()
        .flex()
        .items_start()
        .gap(px(10.))
        .py(px(SERVER_ROW_PADDING))
        .child(icon)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(title)
                .children(refused)
                .children(incompatible)
                .children(machine)
                .children(programs)
                .when_some(server.sync.as_ref(), |column, sync| column.child(sync_line(sync, cx))),
        )
        .into_any_element()
}

const FACT_MARK: IconSize = IconSize::Xs;

/// A server's facts on a line, which wraps between them.
fn facts(facts: Vec<AnyElement>) -> Div {
    div().flex().flex_wrap().items_center().gap_x(px(12.)).gap_y(px(5.)).children(facts)
}

/// One fact of a server, its mark before it, with what `help` says under the pointer.
fn fact(mark: impl IntoElement, text: String, help: Option<(SharedString, String)>, cx: &App) -> AnyElement {
    let c = colors(cx);
    let fact = div()
        .flex()
        .items_center()
        .gap(px(4.))
        .text_size(TextSize::Xs)
        .font_features(tabular_numbers())
        .text_color(c.muted_foreground)
        .whitespace_nowrap()
        .child(div().flex_shrink_0().flex().child(mark))
        .child(text);
    match help {
        Some((id, help)) => fact.id(id).tooltip(tooltip(help)).into_any_element(),
        None => fact.into_any_element(),
    }
}

fn description(server: &Server) -> String {
    if server.deleting {
        return "Deleting".into();
    }
    if server.state != State::Connected {
        return state_label(server);
    }
    let mut agents: Vec<_> = server.agents.iter().collect();
    agents.sort_by_key(|(agent, _)| agent_name(**agent));
    let agents: Vec<String> =
        agents.into_iter().map(|(agent, version)| format!("{} {version}", agent_name(*agent))).collect();
    let installed = if agents.is_empty() { "no provider installed".to_string() } else { agents.join(", ") };
    format!("Connected · Version {} · {installed}", server.version)
}

/// Why its accounts can't be shown or changed, if they can't.
fn accounts_unavailable(server: &Server) -> Option<String> {
    if server.state != State::Connected {
        return Some(description(server));
    }
    (!server.switches_accounts()).then(|| "Update it to give its providers more accounts".into())
}

/// `rows` with a line between each and the next.
fn divided(rows: Vec<AnyElement>, cx: &App) -> Vec<AnyElement> {
    let mut shown = Vec::new();
    for row in rows {
        if !shown.is_empty() {
            shown.push(divider_on(Surface::Card, cx).into_any_element());
        }
        shown.push(row);
    }
    shown
}

fn server_label(server: &Server, cx: &App) -> AnyElement {
    let deleting = server.deleting.then(|| "Deleting".to_string());
    label(server.name.clone(), deleting, Some(server.icon), Cut::Wraps, cx)
}

/// A removed server's name, with the bots of it that can be taken over under it, one to a line.
fn removed_server_label(server: &Server, has_takers: bool, cx: &App) -> AnyElement {
    if server.copied_bots.is_empty() {
        return server_label(server, cx);
    }
    let c = colors(cx);
    let faces = server.copied_bots.iter().map(|bot| {
        let face = bot_face(&bots::drawing(bot.face.shape), face_color(bot.face.color.token(), cx), BOT_FACE.side());
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_color(c.foreground)
            .child(face)
            .child(div().min_w_0().truncate().child(bot.name.clone()))
    });
    let caption = if has_takers { RESTORED_BOTS_CAPTION } else { NO_BOT_TAKERS_CAPTION };
    let footer = div()
        .pt(px(4.))
        .flex()
        .flex_col()
        .gap(px(6.))
        .text_size(TextSize::Xs)
        .children(faces)
        .child(div().text_color(c.muted_foreground).child(caption));
    let deleting = server.deleting.then(|| "Deleting".to_string());
    footed_label(server.name.clone(), deleting, Some(server.icon), Cut::Wraps, Some(footer.into_any_element()), cx)
}

/// Stands in for a server's menu while it is deleted completely.
fn deleting_button(id: impl Into<ElementId>, size: ControlSize) -> ActionButton {
    ActionButton::new(id, "Delete").variant(Variant::Outline).size(size).pending(true).pending_title("Deleting")
}

const BRANCH_LABEL_INSET: f32 = 4.;

/// How a server's writer is told to name the branches it makes, to change and to put back.
pub struct BranchInstructions {
    store: Entity<Store>,
    server: Server,
    text: Entity<gpui_kit::component::input::TextareaState>,
    _subscription: Subscription,
}

impl BranchInstructions {
    fn new(store: Entity<Store>, server: &Server, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let text = text_area_state("How to name a branch", 3, 16, window, cx);
        let instructions = server.branch_instructions.clone();
        text.update(cx, |text, cx| text.set_value(instructions, window, cx));
        let subscription = cx.observe(&text, |_, _, cx| cx.notify());
        Self { store, server: server.clone(), text, _subscription: subscription }
    }

    fn follow(&mut self, server: &Server, window: &mut Window, cx: &mut Context<Self>) {
        if server.branch_instructions != self.server.branch_instructions {
            let instructions = server.branch_instructions.clone();
            self.text.update(cx, |text, cx| text.set_value(instructions, window, cx));
        }
        self.server = server.clone();
        cx.notify();
    }

    fn changed(&self, cx: &App) -> bool {
        self.text.read(cx).value().trim() != self.server.branch_instructions
    }
}

impl Render for BranchInstructions {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let changed = self.changed(cx);
        let unchanged = self.server.names_branches_by_default() && !changed;
        let suffix = self.server.random_branch_suffix.map(|on| {
            let (store, server) = (self.store.clone(), self.server.clone());
            let switch = Switch::new("random-branch-suffix", on).on_change(move |on, _, cx| {
                store.update(cx, |store, cx| {
                    store.set_random_branch_suffix(on, &server);
                    cx.notify();
                })
            });
            let caption = Some(RANDOM_BRANCH_SUFFIX_CAPTION.to_string());
            let label = label("Random suffix", caption, None, Cut::Wraps, cx);
            div().flex().items_center().gap(px(12.)).px(px(BRANCH_LABEL_INSET)).child(label).child(switch)
        });
        div().flex().flex_col().gap(px(6.)).child(TextArea::new(&self.text).surface(Surface::Card)).child(
            div()
                .flex()
                .items_center()
                .mt(px(2.))
                .children(suffix)
                .child(div().flex_1())
                .child(large("branch-reset", "Reset").disabled(unchanged).margin(beside(0., 4.)).on_click(cx.listener(
                    |this, _, window, cx| {
                        let default = this.server.default_branch_instructions.clone();
                        this.text.update(cx, |text, cx| text.set_value(default, window, cx));
                        let id = this.server.id.clone();
                        this.store.update(cx, |store, _| store.reset_branch_names(&id));
                    },
                )))
                .child(large("branch-save", "Save").primary().disabled(!changed).margin(beside(4., 0.)).on_click(
                    cx.listener(|this, _, _, cx| {
                        let (text, id) = (this.text.read(cx).value().to_string(), this.server.id.clone());
                        this.store.update(cx, |store, _| store.set_branch_instructions(Some(text), &id));
                    }),
                )),
        )
    }
}

/// The shell script that runs in each new worktree of a project before the agent starts there.
pub struct SetupSheet {
    store: Entity<Store>,
    page: WeakEntity<SettingsPage>,
    project: Project,
    script: Entity<gpui_kit::component::input::TextareaState>,
    /// It has closed and fades out.
    pub leaving: bool,
}

impl SetupSheet {
    fn new(
        store: Entity<Store>,
        page: WeakEntity<SettingsPage>,
        project: Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let script = text_area_state("cp \"$MOTILE_PROJECT/.env\" . && pnpm install", 5, 14, window, cx);
        let written = project.setup.clone().unwrap_or_default();
        script.update(cx, |script, cx| {
            script.set_value(written, window, cx);
            script.focus(window, cx);
        });
        Self { store, page, project, script, leaving: false }
    }

    fn close(&self, cx: &mut App) {
        let _ = self.page.update(cx, |page, cx| {
            page.setup = None;
            cx.notify();
        });
    }

    fn save(&self, cx: &mut App) {
        let script = self.script.read(cx).value().to_string();
        let project = self.project.clone();
        self.store.update(cx, |store, _| store.set_setup(&project, script));
        self.close(cx);
    }
}

impl Render for SetupSheet {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let c = colors(cx);
        let content = div()
            .p(px(20.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .text_color(c.foreground)
            .child(
                div()
                    .text_size(TextSize::Lg)
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("Worktree Setup for {}", self.project.name)),
            )
            .child(div().text_size(TextSize::Xxs).text_color(c.muted_foreground).child(
                "A shell script that runs in each new worktree before the agent starts there, to install what the work needs. $MOTILE_PROJECT is the project's folder, as in: cp \"$MOTILE_PROJECT/.env\" . && pnpm install",
            ))
            .child(TextArea::new(&self.script).monospaced(true))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .child(
                        ActionButton::new("setup-cancel", "Cancel").ghost()
                            .margin(beside(0., 4.))
                            .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                    )
                    .child(
                        ActionButton::new("setup-save", "Save")
                            .primary()
                            .margin(beside(4., 0.))
                            .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                    ),
            );
        let (close, save) = (cx.entity().downgrade(), cx.entity().downgrade());
        modal("setup", content, move |_, cx| {
            close.update(cx, |this, cx| this.close(cx)).ok();
        })
        .on_return(move |_, cx| {
            save.update(cx, |this, cx| this.save(cx)).ok();
        })
        .width(440.)
        .leaving(self.leaving)
    }
}

/// "18:00" as the clock here writes it.
fn clock_title(at: &str) -> String {
    let today = chrono::Local::now().date_naive();
    let time = chrono::NaiveTime::parse_from_str(at, "%H:%M").ok();
    let time = time.and_then(|time| today.and_time(time).and_local_timezone(chrono::Local).earliest());
    time.map_or_else(|| at.to_string(), |time| format::date(time.timestamp() as f64, "jmm", "%H:%M"))
}

/// The choices of how long a read thread stays quiet before it is archived, in days; 0 never.
const AUTO_ARCHIVE_CHOICES: [u32; 6] = [0, 1, 3, 7, 14, 30];

fn auto_archive_label(days: u32) -> String {
    match days {
        0 => "Never".into(),
        1 => "After 1 Day".into(),
        days => format!("After {days} Days"),
    }
}
