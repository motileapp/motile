//! A new version of the client where the sidebar ends, and what stands at the end of a server's
//! line: `UpdateViews.swift`. Settings draws both too, in another variant and size.

use gpui_kit::prelude::*;
use gpui_kit::*;
use motile_core::link::State;
use motile_protocol::wire::RestartWhen;

use super::{BUTTON_OUTSET, SIDEBAR_EDGE, stop_press};
use crate::format;
use crate::models::{AgentRelease, AgentReleaseExt, Server, ServerUpdate, agent_name};
use crate::store::Store;
use crate::store::gateway::GatewayVersion;
use crate::store::settings::SettingsEntry;
use crate::theme::{ControlSize, IconSize, Surface, TextSize, colors};
use crate::ui::control::turning_symbol;
use crate::ui::menu::Menu;
use crate::ui::parts::progress_bar;
use crate::ui::{ActionButton, ActionMenu, Spinner, Variant, beside, icons, tabular_numbers, text_width, tooltip};
use crate::updater::UpdateState;

/// The room in a line of the sidebar after its mark and the gap that follows it.
fn line_room(store: &Store, window: &Window) -> f32 {
    let sidebar = crate::main_view::shown_sidebar_width(store, f32::from(window.viewport_size().width));
    sidebar - SIDEBAR_EDGE - (SIDEBAR_EDGE - BUTTON_OUTSET) - IconSize::Md.side() - 7.
}

/// `text`, or `short` where `room` is too narrow for it.
fn fitting(text: String, short: &str, weight: FontWeight, room: f32, window: &mut Window) -> String {
    if text_width(&text, TextSize::Xs, weight, window) <= room { text } else { short.into() }
}

/// What an update is at, after its symbol.
#[derive(IntoElement)]
pub struct UpdateLabel {
    text: SharedString,
    symbol: &'static str,
    tint: Option<Hsla>,
    turning: bool,
}

impl UpdateLabel {
    pub fn new(text: impl Into<SharedString>, symbol: &'static str) -> Self {
        Self { text: text.into(), symbol, tint: None, turning: false }
    }

    pub fn up_to_date(cx: &App) -> Self {
        Self::new("Up to date", "circle-check").tint(colors(cx).success)
    }

    pub fn tint(mut self, tint: Hsla) -> Self {
        self.tint = Some(tint);
        self
    }

    fn turning(mut self, turning: bool) -> Self {
        self.turning = turning;
        self
    }
}

impl RenderOnce for UpdateLabel {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let tint = self.tint.unwrap_or(colors(cx).muted_foreground);
        div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(7.))
            .child(
                super::shelves::line_mark(turning_symbol(self.symbol.into(), IconSize::Sm, self.turning))
                    .text_color(tint),
            )
            .child(div().min_w_0().text_size(TextSize::Xs).font_weight(FontWeight::MEDIUM).truncate().child(self.text))
    }
}

/// A new version of the client: the offer, the download as it goes, and the restart that
/// finishes it.
#[derive(IntoElement)]
pub struct AppUpdateRow {
    store: Entity<Store>,
    variant: Variant,
    size: ControlSize,
    surface: Surface,
}

impl AppUpdateRow {
    pub fn new(store: &Entity<Store>) -> Self {
        Self {
            store: store.clone(),
            variant: Variant::Secondary,
            size: ControlSize::Small,
            surface: Surface::Background,
        }
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    fn button(&self, id: &'static str, title: &'static str, run: fn(&mut Store, &mut Context<Store>)) -> ActionButton {
        let store = self.store.clone();
        ActionButton::new(id, title).surface(self.surface).on_click(move |_, _, cx| {
            store.update(cx, |store, cx| {
                run(store, cx);
                cx.notify();
            })
        })
    }
}

/// A line of the row: the label, and what can be done after it.
pub(super) fn line(label: UpdateLabel, trailing: Vec<AnyElement>) -> Div {
    div()
        .w_full()
        .min_h(px(ControlSize::Small.height()))
        .flex()
        .items_center()
        .gap(px(7.))
        .child(label)
        .child(div().flex_1().min_w(px(4.)))
        .children(trailing)
}

impl RenderOnce for AppUpdateRow {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let (state, checking) = {
            let updater = &self.store.read(cx).updater;
            (updater.state.clone(), updater.checking)
        };
        let size = self.size;
        match state {
            UpdateState::Idle if checking => {
                line(UpdateLabel::new("Checking for updates", "refresh-cw").turning(true), vec![])
            }
            UpdateState::Idle => div(),
            UpdateState::UpToDate => line(UpdateLabel::up_to_date(cx), vec![]),
            UpdateState::Available(version) => line(
                UpdateLabel::new(format!("v{version} is available"), "circle-arrow-down").tint(c.success),
                vec![
                    self.button("app-update", "Update", |store, cx| store.updater.install(cx))
                        .variant(self.variant)
                        .size(size)
                        .into_any_element(),
                ],
            ),
            UpdateState::Downloading(version, fraction) => {
                let store = self.store.clone();
                let cancel = ActionButton::icon("cancel-update", "x", "Cancel the download")
                    .size(size)
                    .surface(self.surface)
                    .on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            store.updater.cancel_download();
                            cx.notify();
                        })
                    });
                let percent = div()
                    .text_size(TextSize::Xs)
                    .text_color(c.muted_stronger_foreground)
                    .font_features(tabular_numbers())
                    .child(format!("{}%", (fraction * 100.) as u32));
                div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(line(
                        UpdateLabel::new(format!("Downloading v{version}"), "circle-arrow-down").tint(c.foreground),
                        vec![percent.into_any_element(), cancel.into_any_element()],
                    ))
                    .child(progress_bar(fraction, self.surface, cx))
            }
            UpdateState::Installing(version) => line(
                UpdateLabel::new(format!("Installing v{version}"), "circle-arrow-down").tint(c.foreground),
                vec![
                    div()
                        .text_color(c.muted_foreground)
                        .child(Spinner::new(ControlSize::Small.symbol()).render(cx))
                        .into_any_element(),
                ],
            ),
            UpdateState::Ready(version) => {
                let restart = ActionButton::new("app-restart", "Restart")
                    .small()
                    .surface(self.surface)
                    .on_click(|_, _, cx| crate::updater::relaunch(cx));
                line(
                    UpdateLabel::new(format!("v{version} is installed"), "circle-check").tint(c.success),
                    vec![restart.into_any_element()],
                )
            }
            UpdateState::Failed(message) => div()
                .w_full()
                .flex()
                .flex_col()
                .gap(px(4.))
                .child(line(
                    UpdateLabel::new("The update didn’t work", "triangle-alert"),
                    vec![
                        self.button("app-retry", "Try Again", |store, cx| store.updater.retry(cx))
                            .small()
                            .pending(checking)
                            .into_any_element(),
                    ],
                ))
                .child(div().text_size(TextSize::Xs).text_color(c.muted_foreground).child(message)),
        }
    }
}

/// That a newer release is out for the gateway, where the sidebar ends: its settings are seldom
/// open. Motile can't update a gateway the user deployed, so its button says how to. What it says is
/// as the gateway was last seen.
#[derive(IntoElement)]
pub struct GatewayUpdateRow {
    store: Entity<Store>,
}

impl GatewayUpdateRow {
    pub fn new(store: &Entity<Store>) -> Self {
        Self { store: store.clone() }
    }

    pub fn shows(store: &Store) -> bool {
        let Some(gateway) = store.gateway.view.as_ref().filter(|gateway| gateway.exists) else { return false };
        gateway.behind(store.updater.latest.as_deref())
    }
}

impl RenderOnce for GatewayUpdateRow {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let handle = self.store.clone();
        let version = format!("Gateway v{}", store.updater.latest.as_deref().unwrap_or_default());
        let update = ActionButton::new("gateway-update", "Update").help("How to update your gateway").small().on_click(
            move |_, _, cx| {
                handle.update(cx, |store, cx| {
                    store.explain_gateway_update();
                    cx.notify();
                })
            },
        );
        let room = line_room(store, window) - 7. - 4. - 7. - update.natural_width(window, cx);
        let text = fitting(format!("{version} is available"), &version, FontWeight::MEDIUM, room, window);
        line(UpdateLabel::new(text, "waypoints").tint(c.success), vec![update.into_any_element()])
    }
}

/// What stands at the end of a server's line: the offer to update it, the update as it goes, or
/// `otherwise`. While agents work there, the server restarts once they have finished, or at once
/// with their threads going on after.
/// Its buttons take their own presses, so that a line that moves isn't picked up by them.
#[derive(IntoElement)]
pub struct ServerUpdateStatus {
    store: Entity<Store>,
    server: Server,
    variant: Variant,
    size: ControlSize,
    surface: Surface,
    otherwise: Option<AnyElement>,
    margin: Edges<f32>,
    button_only: bool,
    agents: bool,
}

impl ServerUpdateStatus {
    pub fn new(store: &Entity<Store>, server: &Server) -> Self {
        Self {
            store: store.clone(),
            server: server.clone(),
            variant: Variant::Secondary,
            size: ControlSize::Small,
            surface: Surface::Background,
            otherwise: None,
            margin: Edges::default(),
            button_only: false,
            agents: true,
        }
    }

    /// Whether it offers to update the server's agents too, which the Servers settings leave to the
    /// Agents page.
    pub fn agents(mut self, agents: bool) -> Self {
        self.agents = agents;
        self
    }

    /// Only the offer to update and to restart, without how the update goes, which the server's
    /// dropdown says under its uptime.
    pub fn button_only(mut self) -> Self {
        self.button_only = true;
        self
    }

    /// Room beside what it shows, which its button takes as its own.
    pub fn margin(mut self, margin: Edges<f32>) -> Self {
        self.margin = margin;
        self
    }

    pub fn variant(mut self, variant: Variant) -> Self {
        self.variant = variant;
        self
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn surface(mut self, surface: Surface) -> Self {
        self.surface = surface;
        self
    }

    pub fn otherwise(mut self, otherwise: impl IntoElement) -> Self {
        self.otherwise = Some(otherwise.into_any_element());
        self
    }

    fn update(&self, when: RestartWhen) -> impl Fn(&mut Window, &mut App) + 'static {
        let (store, server) = (self.store.clone(), self.server.clone());
        move |_, cx| {
            store.update(cx, |store, cx| {
                store.update_server(&server, when);
                cx.notify();
            })
        }
    }

    fn queued(&self, act: fn(&mut Store, &Server)) -> impl Fn(&mut Window, &mut App) + Clone + 'static {
        let (store, server) = (self.store.clone(), self.server.clone());
        move |_, cx| store.update(cx, |store, _| act(store, &server))
    }
}

impl ServerUpdateStatus {
    /// What it says of the server's agents once the server itself needs nothing: their updates as
    /// they go, those that just finished, those that failed, or the offer to update those behind.
    fn agents_status(&self, store: &Store, window: &mut Window, cx: &App) -> Option<AnyElement> {
        let c = colors(cx);
        let server = &self.server;
        let margin = self.margin;
        let id = |name: &str| SharedString::from(format!("{name}-{}", server.id));
        let symbol = self.size.symbol();
        // After the name, which gives up its room first, and the spacer.
        let room = line_room(store, window) - 7. - 4. - 7. - 6. - symbol.side() - margin.left - margin.right;
        let updating: Vec<&AgentRelease> = server.agent_releases.iter().filter(|release| release.updating()).collect();
        if let Some(first) = updating.first() {
            let named = |release: &AgentRelease| format!("{} {}", release.pending_title(), agent_name(release.agent));
            let text = match updating.len() {
                1 => named(first),
                count => format!("Updating {count} agents"),
            };
            let help: Vec<String> = updating.iter().map(|release| named(release)).collect();
            return Some(
                div()
                    .id(id("agents-updating"))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(margin.left))
                    .pr(px(margin.right))
                    .text_color(c.muted_foreground)
                    .child(div().text_size(TextSize::Xs).whitespace_nowrap().child(fitting(
                        text,
                        first.pending_title(),
                        FontWeight::NORMAL,
                        room,
                        window,
                    )))
                    .child(Spinner::new(symbol).render(cx))
                    .tooltip(tooltip(help.join("\n")))
                    .into_any_element(),
            );
        }
        let updated = store.agents_updated.get(&server.id).filter(|_| server.agents_behind().is_empty());
        if let Some(first) = updated.and_then(|updated| updated.first()) {
            let text = match updated.map_or(0, Vec::len) {
                1 => format!(
                    "{} {}",
                    agent_name(first.agent),
                    first.version.as_ref().map_or("updated".into(), |version| format!("v{version}"))
                ),
                count => format!("{count} agents updated"),
            };
            return Some(
                div()
                    .id(id("agents-updated"))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .pl(px(margin.left))
                    .pr(px(margin.right))
                    .child(icons::symbol("circle-check", symbol).text_color(c.success))
                    .child(
                        div()
                            .text_size(TextSize::Xs)
                            .text_color(c.muted_foreground)
                            .whitespace_nowrap()
                            .child(fitting(text, "Updated", FontWeight::NORMAL, room, window)),
                    )
                    .tooltip(tooltip(
                        "New threads use the new versions. Running agents keep theirs until they start again.",
                    ))
                    .into_any_element(),
            );
        }
        let failed: Vec<&AgentRelease> =
            server.agent_releases.iter().filter(|release| release.failure().is_some()).collect();
        if !failed.is_empty() {
            let names: Vec<String> = failed.iter().map(|release| format!("{}'s", agent_name(release.agent))).collect();
            let names: Vec<&str> = names.iter().map(String::as_str).collect();
            let help = format!(
                "{} {} on {} didn't work. See why in the Agent Providers settings.",
                format::list(&names),
                if failed.len() == 1 { "update" } else { "updates" },
                server.short_name
            );
            let store = self.store.clone();
            // What failed is said in full on the Agent Providers page, which tries it again.
            return Some(stop_press(
                ActionButton::new(id("agents-failed"), "Failed")
                    .symbol("triangle-alert")
                    .help(help)
                    .tint(Some(c.warning))
                    .variant(self.variant)
                    .size(self.size)
                    .surface(self.surface)
                    .margin(beside(margin.left, margin.right))
                    .on_click(move |_, _, cx| {
                        store.update(cx, |store, cx| {
                            if let Some(entry) = SettingsEntry::group("agent-accounts") {
                                store.open_settings_found(&entry, cx);
                            }
                            cx.notify();
                        })
                    }),
            ));
        }
        let behind = server.agents_behind();
        if behind.is_empty() || !server.connected() {
            return None;
        }
        let versions: Vec<String> = behind
            .iter()
            .map(|release| format!("{} v{}", agent_name(release.agent), release.latest.as_deref().unwrap_or_default()))
            .collect();
        let versions: Vec<&str> = versions.iter().map(String::as_str).collect();
        let help = format!("Update {} on {}", format::list(&versions), server.short_name);
        let agents: Vec<_> = behind.iter().map(|release| release.agent).collect();
        let (store, updated) = (self.store.clone(), server.clone());
        Some(stop_press(
            ActionButton::new(id("update-agents"), "Update")
                .help(help)
                .variant(self.variant)
                .size(self.size)
                .surface(self.surface)
                .margin(beside(margin.left, margin.right))
                .on_click(move |_, _, cx| {
                    store.update(cx, |store, cx| {
                        for agent in &agents {
                            store.update_agent(*agent, &updated);
                        }
                        cx.notify();
                    })
                }),
        ))
    }
}

/// How a server's update goes, under its uptime in its dropdown, and whether a spinner goes with it.
pub fn update_note(update: &ServerUpdate) -> (String, bool) {
    if update.waiting && !update.restarting {
        return ("Update installed, restarts once agents finish.".into(), false);
    }
    (progress(update), true)
}

fn progress(update: &ServerUpdate) -> String {
    if update.restarting {
        return "Restarting".into();
    }
    match update.fraction {
        Some(fraction) => format!("Updating {}%", (fraction * 100.) as u32),
        None => "Updating".into(),
    }
}

impl RenderOnce for ServerUpdateStatus {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let c = colors(cx);
        let store = self.store.read(cx);
        let server = &self.server;
        let id = |name: &str| SharedString::from(format!("{name}-{}", server.id));
        let update = store.server_update(server).cloned();
        let margin = self.margin;
        if update.as_ref().is_some_and(|update| update.waiting && !update.restarting) {
            let restart = self.update(RestartWhen::Now);
            return div()
                .id(id("waiting"))
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(margin.left))
                .when(!self.button_only, |row| {
                    row.child(div().text_size(TextSize::Xs).text_color(c.muted_foreground).child("Waiting"))
                })
                .child(stop_press(
                    ActionButton::new(id("restart-now"), "Restart Now")
                        .help(format!(
                            "Stop the agents on {} and restart it. Their threads continue once it is back.",
                            server.short_name
                        ))
                        .variant(self.variant)
                        .size(self.size)
                        .surface(self.surface)
                        .margin(beside(0., margin.right))
                        .on_click(move |_, window, cx| restart(window, cx)),
                ))
                .tooltip(tooltip(format!("{} restarts once its agents have finished", server.short_name)))
                .into_any_element();
        }
        if self.button_only && update.is_some() {
            return div().into_any_element();
        }
        if let Some(update) = update {
            return div()
                .flex()
                .items_center()
                .gap(px(6.))
                .pl(px(margin.left))
                .pr(px(margin.right))
                .text_color(c.muted_foreground)
                .child(div().text_size(TextSize::Xs).font_features(tabular_numbers()).child(progress(&update)))
                .child(Spinner::new(self.size.symbol()).render(cx))
                .into_any_element();
        }
        if store.has_queued_update(server) {
            let cancel = self.queued(Store::cancel_queued_update);
            return ActionMenu::new(id("queued-menu"), "Queued", move |_, _| {
                let cancel = cancel.clone();
                Menu::new().item("Cancel Update", move |window, cx| cancel(window, cx))
            })
            .margin(beside(margin.left, margin.right))
            .button(|button| {
                button
                    .help(format!("{} updates when it's back", server.short_name))
                    .variant(self.variant)
                    .size(self.size)
                    .surface(self.surface)
            })
            .into_any_element();
        }
        if store.can_queue_update(server) {
            let queue = self.queued(Store::queue_update);
            return stop_press(
                ActionButton::new(id("queue-update"), "Update")
                    .help(format!("Update {} when it's back", server.short_name))
                    .variant(self.variant)
                    .size(self.size)
                    .surface(self.surface)
                    .margin(beside(margin.left, margin.right))
                    .on_click(move |_, window, cx| queue(window, cx)),
            );
        }
        if server.state == State::ClientOutdated {
            let store = self.store.clone();
            let mut button = ActionButton::new(id("update-app"), "Update App");
            if let Some(error) = server.error.clone() {
                button = button.help(error);
            }
            return stop_press(
                button
                    .variant(self.variant)
                    .size(self.size)
                    .surface(self.surface)
                    .margin(beside(margin.left, margin.right))
                    .on_click(move |_, _, cx| store.update(cx, |store, cx| store.updater.update(cx))),
            );
        }
        if !store.is_outdated(server) {
            if let Some(status) =
                (self.agents && !self.button_only).then(|| self.agents_status(store, window, cx)).flatten()
            {
                return status;
            }
            let otherwise = self.otherwise.unwrap_or_else(|| div().into_any_element());
            if margin == Edges::default() {
                return otherwise;
            }
            return div().flex().pl(px(margin.left)).pr(px(margin.right)).child(otherwise).into_any_element();
        }
        let version = store.updater.latest.clone().unwrap_or_default();
        if store.is_busy(server) && server.can_choose_restart() {
            let (later, now) = (self.update(RestartWhen::Idle), self.update(RestartWhen::Now));
            let later = std::rc::Rc::new(later);
            let now = std::rc::Rc::new(now);
            return ActionMenu::new(id("update-menu"), "Update", move |_, _| {
                let (later, now) = (later.clone(), now.clone());
                Menu::new()
                    .item("Update When Agents Finish", move |window, cx| later(window, cx))
                    .item("Update Now and Auto-Resume Agents", move |window, cx| now(window, cx))
            })
            .margin(beside(margin.left, margin.right))
            .button(|button| {
                button
                    .help(format!(
                        "Agents are working on {}. Update it once they finish, or now: they stop and continue once it is back.",
                        server.short_name
                    ))
                    .variant(self.variant)
                    .size(self.size)
                    .surface(self.surface)
            })
            .into_any_element();
        }
        let help = if server.can_choose_restart() {
            format!("Install version {version} on {}. It restarts once no agent works there.", server.short_name)
        } else {
            format!("Install version {version} on {}. It restarts, and no agent may be working.", server.short_name)
        };
        let update = self.update(RestartWhen::Idle);
        stop_press(
            ActionButton::new(id("update"), "Update")
                .help(help)
                .variant(self.variant)
                .size(self.size)
                .surface(self.surface)
                .margin(beside(margin.left, margin.right))
                .on_click(move |_, window, cx| update(window, cx)),
        )
    }
}
