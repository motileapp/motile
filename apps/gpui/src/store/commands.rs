//! What the keyboard shortcuts' commands do, what their conditions ask about the app, the
//! threads' keys in the sidebar, and what Esc does when nothing focused claims it.

use std::collections::HashMap;
use std::time::Duration;

use gpui_kit::prelude::*;
use gpui_kit::*;

use super::composer::AfterSending;
use super::integrations::Integration;
use super::shortcuts::ShortcutContext;
use super::usage::{UsageMeasure, UsagePeriod, UsageTab};
use super::{ComposerScope, PanelPage, Selection, Store};
use crate::countdown::Countdown;
use crate::models::{Project, ThreadInfo};
use crate::panel::state::PanelTab;
use crate::theme::Appearance;

/// How long the modifiers of the threads' keys are held before the keys show, so that a quick
/// ⌘C doesn't flash them.
const HINT_DELAY: Duration = Duration::from_millis(200);
/// How long a shortcut's notice stays.
const NOTICE_LASTS: Duration = Duration::from_millis(1500);

/// What a shortcut did that nothing else on screen shows, said for a moment under the toast.
#[derive(Clone, PartialEq, Debug)]
pub enum Notice {
    Theme(Appearance),
    Copied(String),
}

impl Store {
    /// Says what a shortcut did for a moment, beside whatever toast is up.
    pub fn flash(&mut self, notice: Notice, cx: &mut Context<Self>) {
        self.notice_serial += 1;
        self.notice = Some(notice);
        self.refresh_holds(cx);
        Countdown::start(self, |store| &mut store.notice_countdown, NOTICE_LASTS, |store, _| store.notice = None, cx);
    }

    pub fn dismiss_notice(&mut self, cx: &mut Context<Self>) {
        self.notice_countdown.cancel();
        self.toast_holds.remove("notice");
        self.notice = None;
        self.refresh_holds(cx);
    }

    /// Dismisses the notice if it is still the one with `serial`, as a swipe that threw it does.
    pub fn dismiss_notice_if(&mut self, serial: u64, cx: &mut Context<Self>) {
        if self.notice.is_some() && self.notice_serial == serial {
            self.dismiss_notice(cx);
        }
    }

    /// Tells one notice from the next, so that a new one starts in place.
    pub fn notice_serial(&self) -> u64 {
        self.notice_serial
    }

    /// The names that hold now for the rules' conditions, with what has the keys: the composer,
    /// or another field to type in.
    pub fn shortcut_context(&self, composer_focus: bool, editable_focus: bool) -> ShortcutContext {
        let mut context = Vec::new();
        if composer_focus {
            context.push("composerFocus");
        }
        if editable_focus {
            context.push("editableFocus");
        }
        if self.selected_thread().is_some() {
            context.push("threadOpen");
            if self.activity.running {
                context.push("turnRunning");
            }
        }
        if self.right_panel.is_open {
            context.push("rightPanelOpen");
        }
        if self.settings.section.is_some() {
            context.push("settingsOpen");
        }
        if self.shows_usage {
            context.push("usagePageOpen");
        }
        if self.composer_picker.is_some() || self.bots.new_bot.as_ref().is_some_and(|form| form.picking) {
            context.push("modelPickerOpen");
        }
        if self.find.shown {
            context.push("findOpen");
        }
        if self.undo_takes_keys() {
            context.push("undoOffered");
        }
        if self.dictation_shown() {
            context.push("dictating");
        }
        context
    }

    /// The threads Send and Go to Next Thread goes on through: the top of the sidebar's, as it
    /// lists them, or what its search found.
    pub(super) fn next_threads(&self) -> Vec<ThreadInfo> {
        if !self.is_searching_threads() {
            return self.top_threads().cloned().collect();
        }
        self.search_results().into_iter().filter_map(|result| result.thread().cloned()).collect()
    }

    /// The keys that open each of the sidebar's first rows, while they are held.
    pub fn jump_hints(&self) -> HashMap<Selection, String> {
        if !self.shows_jump_hints {
            return HashMap::new();
        }
        let mut hints = HashMap::new();
        for (index, row) in self.sidebar_rows(None).into_iter().take(9).enumerate() {
            let Some(keys) = self.shortcuts.label(&format!("thread.jump.{}", index + 1)) else { continue };
            hints.entry(row).or_insert(keys);
        }
        hints
    }

    /// The modifiers held changed: once those of the threads' keys are held alone for a moment,
    /// the sidebar shows the keys.
    pub fn hold_modifiers(&mut self, held: Modifiers, cx: &mut Context<Self>) {
        self.jump_hint_task = None;
        let held = Modifiers { function: false, ..held };
        self.release_dictation(held, cx);
        let route_open = self.panel.is_some() || self.settings.section.is_some() || self.composer_picker.is_some();
        if !held.modified() || route_open || self.shortcuts.modifiers("thread.jump.1") != Some(held) {
            self.shows_jump_hints = false;
            return;
        }
        self.jump_hint_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HINT_DELAY).await;
            let _ = this.update(cx, |store, cx| {
                store.shows_jump_hints = true;
                cx.notify();
            });
        }));
    }

    /// Runs the command. Whether there was anything for it to do; without, the keys go on to
    /// whatever else takes them. What the window itself does is `keyboard::perform`'s.
    pub fn perform(&mut self, command: &str, cx: &mut Context<Self>) -> bool {
        if let Some(place) = command.strip_prefix("thread.jump.").and_then(|place| place.parse::<usize>().ok()) {
            if self.composer_picker.is_some() {
                return false;
            }
            return (1..=9).contains(&place) && self.show_thread_at(place - 1, cx);
        }
        if let Some(place) = command.strip_prefix("modelPicker.jump.").and_then(|place| place.parse::<usize>().ok()) {
            if self.composer_picker.is_none() || !(1..=9).contains(&place) {
                return false;
            }
            self.composer_picker_jump = Some(place - 1);
            return true;
        }
        if matches!(command, "modelPicker.previousProvider" | "modelPicker.nextProvider") {
            if self.composer_picker.is_none() {
                return false;
            }
            self.composer_picker_provider_step = Some(if command == "modelPicker.nextProvider" { 1 } else { -1 });
            return true;
        }
        if let Some(change) = usage_command(command) {
            if !self.shows_usage {
                return false;
            }
            match change {
                UsageChange::Tab(tab) => self.set_usage_tab(tab),
                UsageChange::Spend(measure) => {
                    self.set_usage_measure(measure);
                    self.set_usage_tab(UsageTab::Spend);
                }
                UsageChange::Period(period) => self.set_usage_period(period),
            }
            return true;
        }
        if self.chat_open() && thread_only(command) {
            return false;
        }
        match command {
            "dictation.toggle" => return self.toggle_dictation(false, cx),
            "dictation.send" => return self.toggle_dictation(true, cx),
            "dictation.cancel" if self.dictation_shown() => self.cancel_dictation(),
            "commandPalette.toggle" => return self.toggle_panel(PanelPage::Commands),
            "threadPicker.toggle" => return self.toggle_panel(PanelPage::Threads),
            "filePicker.toggle" => return self.toggle_panel(PanelPage::Files),
            "projectSearch.toggle" => return self.toggle_panel(PanelPage::Contents),
            "appearance.choose" => return self.toggle_panel(PanelPage::Appearance),
            "search.focus" => {
                if self.panel.is_some() {
                    return false;
                }
                if self.route_shown() {
                    self.close_route();
                }
                self.prefs.set("sidebar.hidden", false);
                self.search_focus_requests += 1;
            }
            "settings.open" => {
                if !self.account.signed_in {
                    return false;
                }
                self.open_settings(Default::default(), None);
                self.settings.search_focus_asked = true;
            }
            "usage.open" => {
                if !self.account.signed_in {
                    return false;
                }
                self.open_usage();
            }
            "window.new" => cx.defer(|cx| {
                crate::windows::open_new(cx);
            }),
            "appearance.cycle" => {
                let all = Appearance::ALL;
                let current = self.prefs.get::<Appearance>("appearance").unwrap_or_default();
                let index = all.iter().position(|appearance| *appearance == current).unwrap_or(0);
                let next = all[(index + 1) % all.len()];
                self.prefs.set("appearance", next);
                self.flash(Notice::Theme(next), cx);
            }
            "sidebar.toggle" => {
                let hidden = !self.prefs.bool("sidebar.hidden");
                self.prefs.set("sidebar.hidden", hidden);
            }
            "chat.new" => {
                if !self.account.signed_in || !self.has_live_servers() {
                    return false;
                }
                self.new_thread(cx);
            }
            "chat.newLocal" => {
                let Some(key) = self.composer_project(&ComposerScope::Main).map(|project| project.key) else {
                    return false;
                };
                let Some(project) = self.project_to_open(&key).map(|project| project.id.clone()) else { return false };
                self.start_new_thread(Some(project), cx);
            }
            "chat.newWithoutProject" => {
                let Some(project) = self.project_to_open(Project::NO_PROJECT_KEY).map(|project| project.id.clone())
                else {
                    return false;
                };
                self.start_new_thread(Some(project), cx);
            }
            "navigation.back" => return self.go(true, cx),
            "navigation.forward" => return self.go(false, cx),
            "find.next" | "find.previous" => {
                if !self.finds() {
                    return false;
                }
                self.step_find(command == "find.previous", cx);
            }
            "thread.previous" => return self.show_thread_offset(-1, cx),
            "thread.next" => return self.show_thread_offset(1, cx),
            "thread.done" => {
                if self.changeable_thread().is_none() {
                    return false;
                }
                self.toggle_archived(cx);
            }
            "thread.undo" => {
                if self.undo.is_none() {
                    return false;
                }
                self.perform_undo(cx);
            }
            "thread.stop" => {
                if !self.activity.busy() || self.changeable_thread().is_none() {
                    return false;
                }
                self.stop_thread(cx);
            }
            "thread.steerQueuedMessage" => {
                let Some(thread) = self.changeable_thread().map(|thread| thread.id.clone()) else { return false };
                let Some(queued) = self.activity.queued.first().map(|queued| queued.id.clone()) else { return false };
                self.send_now(&thread, &queued);
            }
            "thread.editQueuedMessage" => {
                let Some(thread) = self.changeable_thread().map(|thread| thread.id.clone()) else { return false };
                let Some(queued) = self.activity.queued.last().map(|queued| queued.id.clone()) else { return false };
                self.take_back(&thread, &queued);
            }
            "pullRequest.copyLink" => {
                let Some(url) = self.shown_pull_request().map(|page| page.url.clone()) else { return false };
                cx.write_to_clipboard(ClipboardItem::new_string(url));
                self.flash(Notice::Copied("Link copied".into()), cx);
            }
            "pullRequest.copyNumber" => {
                let Some(number) = self.shown_pull_request().map(|page| page.number) else { return false };
                cx.write_to_clipboard(ClipboardItem::new_string(format!("#{number}")));
                self.flash(Notice::Copied(format!("#{number} copied")), cx);
            }
            "composer.sendAlternate" => {
                let scope = self.typing_in.clone();
                if !self.composer_runs(&scope) || !self.can_send(&scope) {
                    return false;
                }
                self.send_message(&scope, true, cx);
            }
            "composer.sendAndNextThread" | "composer.sendAndNewThread" | "composer.sendBackground" => {
                let main = ComposerScope::Main;
                let starts = command == "composer.sendBackground";
                if self.typing_in != main
                    || self.selected_thread().is_none() != starts
                    || self.asking(&main).is_some()
                    || !self.can_send(&main)
                {
                    return false;
                }
                if command == "composer.sendAndNextThread" {
                    self.send_and_show_next_thread(cx);
                } else {
                    self.send_in_thread(false, AfterSending::NewThread, cx);
                }
            }
            "composer.sendSideChat" => {
                if self.typing_in != ComposerScope::Main
                    || !self.starts_side_chats()
                    || !self.can_send(&ComposerScope::Main)
                {
                    return false;
                }
                self.send_as_side_chat();
            }
            "composer.server" | "composer.cycleServer" => {
                if !self.cycle_server(cx) {
                    return false;
                }
            }
            "composer.branch" => {
                let Some(project) =
                    self.composer_project(&ComposerScope::Main).filter(|project| self.can_switch_branches(project))
                else {
                    return false;
                };
                self.show_branches(&project);
            }
            "rightPanel.toggle" => {
                let open = !self.right_panel.is_open;
                self.set_panel_open(open);
            }
            "rightPanel.toggleMaximized" => {
                if !self.can_maximize_panel() {
                    return false;
                }
                self.toggle_panel_maximized();
            }
            "rightPanel.new" => {
                if self.panel_unavailable().is_some() {
                    return false;
                }
                self.open_blank_tab();
            }
            "rightPanel.nextTab" | "rightPanel.previousTab" => {
                if !self.right_panel.is_open || self.panel_tabs().tabs.len() < 2 {
                    return false;
                }
                self.activate_tab_offset(if command == "rightPanel.nextTab" { 1 } else { -1 });
            }
            "rightPanel.diff" => {
                if self.folder_unavailable().is_some() || !self.panel_target().is_some_and(|target| target.repository) {
                    return false;
                }
                self.show_diff(None, None);
            }
            "rightPanel.files" | "rightPanel.agents" | "rightPanel.highlights" | "rightPanel.media" => {
                let unavailable =
                    if command == "rightPanel.files" { self.folder_unavailable() } else { self.panel_unavailable() };
                if unavailable.is_some() {
                    return false;
                }
                self.open_tab(match command {
                    "rightPanel.files" => PanelTab::Files,
                    "rightPanel.agents" => PanelTab::Agents,
                    "rightPanel.highlights" => PanelTab::Highlights,
                    _ => PanelTab::Media,
                });
            }
            "rightPanel.screen" => {
                if !self.shows_screen() {
                    return false;
                }
                self.open_tab(PanelTab::Screen);
            }
            "rightPanel.sideChat" => {
                if !self.starts_side_chats() {
                    return false;
                }
                self.start_side_chat(cx);
            }
            "rightPanel.pullRequest" | "rightPanel.pullRequests" => {
                let all = command == "rightPanel.pullRequests";
                if self.panel_unavailable().is_some()
                    || self.pull_requests_unavailable().is_some()
                    || (all && !self.pull_requests_extended())
                {
                    return false;
                }
                self.open_tab(if all { PanelTab::PullRequests } else { PanelTab::PullRequest });
            }
            "rightPanel.actions" => {
                if self.panel_unavailable().is_some() || self.actions_unavailable().is_some() {
                    return false;
                }
                self.open_tab(PanelTab::Actions);
            }
            "rightPanel.linear" => {
                if self.panel_unavailable().is_some()
                    || !self.is_on(Integration::Linear)
                    || self.linear_unavailable().is_some()
                {
                    return false;
                }
                self.open_tab(PanelTab::Linear);
            }
            "rightPanel.ricrac" => {
                if self.panel_unavailable().is_some()
                    || !self.is_on(Integration::Ricrac)
                    || self.ricrac_unavailable().is_some()
                {
                    return false;
                }
                self.open_tab(PanelTab::Ricrac);
            }
            _ => return false,
        }
        true
    }

    /// Opens the command panel on the page, or closes it when it shows that page.
    fn toggle_panel(&mut self, page: PanelPage) -> bool {
        if self.panel_shown.as_ref() == Some(&page) {
            self.close_panel();
            return true;
        }
        if !self.account.signed_in || self.servers.is_empty() {
            return false;
        }
        self.open_panel(page);
        true
    }

    fn show_thread_at(&mut self, index: usize, cx: &mut Context<Self>) -> bool {
        let Some(row) = self.sidebar_rows(None).into_iter().nth(index) else { return false };
        self.uncover(row, cx);
        true
    }

    /// Opens the row in place of the settings or whatever else covers the threads, and keeps it in
    /// sight in the sidebar.
    fn uncover(&mut self, row: Selection, cx: &mut Context<Self>) {
        self.close_route();
        self.select(row.clone(), cx);
        self.sidebar.stepped_to = Some(row);
    }

    /// Opens the row `offset` places from the open one in the sidebar, round from either end. From
    /// what the sidebar doesn't list, the next is the first and the previous the last.
    fn show_thread_offset(&mut self, offset: isize, cx: &mut Context<Self>) -> bool {
        let mut rows = self.sidebar_rows(Some(&self.selection));
        if rows.is_empty() {
            return false;
        }
        let index = match rows.iter().position(|row| row == &self.selection) {
            Some(open) => open as isize + offset,
            None if offset > 0 => 0,
            None => -1,
        };
        let row = rows.swap_remove(index.rem_euclid(rows.len() as isize) as usize);
        self.uncover(row, cx);
        true
    }

    /// The pull request the right panel shows, while its tab is the one in front.
    fn shown_pull_request(&self) -> Option<&super::pull_requests::Page> {
        if !self.right_panel.is_open {
            return None;
        }
        match self.panel_tabs().active {
            Some(PanelTab::PullRequest | PanelTab::PullRequestNumber(_)) => self.pull_requests.page.value(),
            _ => None,
        }
    }

    /// Whether the composer's controls are out of sight, behind a route or the maximized panel,
    /// so that their keys don't press them.
    pub fn composer_away(&self) -> bool {
        self.route_shown() || self.panel_maximized()
    }

    /// Whether finding in the thread can open: a thread shows, with nothing over it.
    pub fn finds(&self) -> bool {
        self.selected_thread().is_some() && self.panel.is_none() && !self.route_shown()
    }

    /// What Esc does when the focused view claims nothing: leaves the screen's full screen or a
    /// route, restores the maximized right panel, or hides a right panel that only has its blank
    /// tab. Nothing while the command panel, the viewer or the branches have it. Whether it did
    /// anything.
    pub fn escape(&mut self, cx: &mut Context<Self>) -> bool {
        if self.panel.is_some() || self.viewing.is_some() || self.shows_branches || self.composer_picker.is_some() {
            return false;
        }
        if self.screens.full_screen.is_some() {
            self.screens.full_screen = None;
        } else if self.route_shown() {
            self.close_route();
        } else if self.find.active {
            self.close_find(cx);
        } else if self.panel_maximized() {
            self.toggle_panel_maximized();
        } else if self.shown_page().is_some() {
            self.close_page();
        } else if self.right_panel.is_open && self.panel_tabs().is_blank() {
            self.set_panel_open(false);
        } else {
            return false;
        }
        true
    }

    /// Whether the settings, the usage, the New Bot page or a chat's settings show in place of the
    /// thread.
    pub fn route_shown(&self) -> bool {
        self.settings.section.is_some() || self.shows_usage || self.bots.new_bot.is_some() || self.chat_settings_shown()
    }

    /// Whether a bot's or a group chat's settings show, as a page in place of the chat.
    pub fn chat_settings_shown(&self) -> bool {
        self.bots.editing.as_ref().is_some_and(|id| self.bot(id).is_some())
            || self.bots.editing_group.as_ref().is_some_and(|id| self.group(id).is_some())
    }

    /// Leaves the settings, the usage, the New Bot page or a chat's settings for the threads. A
    /// chat's settings left so drop what wasn't saved.
    pub fn close_route(&mut self) {
        self.close_settings();
        self.shows_usage = false;
        self.bots.new_bot = None;
        self.bots.editing = None;
        self.bots.editing_group = None;
    }
}

/// Whether the command acts on what only a thread has: its folder, its branch, its pull requests,
/// its side chats and its integrations' tabs, which a bot's or a group's chat has none of.
fn thread_only(command: &str) -> bool {
    matches!(
        command,
        "chat.newLocal"
            | "composer.branch"
            | "composer.server"
            | "composer.cycleServer"
            | "composer.sendSideChat"
            | "rightPanel.diff"
            | "rightPanel.files"
            | "rightPanel.agents"
            | "rightPanel.highlights"
            | "rightPanel.sideChat"
            | "rightPanel.pullRequest"
            | "rightPanel.pullRequests"
            | "rightPanel.actions"
            | "rightPanel.linear"
            | "rightPanel.ricrac"
    )
}

enum UsageChange {
    Tab(UsageTab),
    Spend(UsageMeasure),
    Period(UsagePeriod),
}

fn usage_command(command: &str) -> Option<UsageChange> {
    Some(match command {
        "usage.cost" => UsageChange::Spend(UsageMeasure::Cost),
        "usage.tokens" => UsageChange::Spend(UsageMeasure::Tokens),
        "usage.limits" => UsageChange::Tab(UsageTab::Limits),
        "usage.period.day" => UsageChange::Period(UsagePeriod::Day),
        "usage.period.week" => UsageChange::Period(UsagePeriod::Week),
        "usage.period.month" => UsageChange::Period(UsagePeriod::Month),
        "usage.period.quarter" => UsageChange::Period(UsagePeriod::Quarter),
        _ => return None,
    })
}
