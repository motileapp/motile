//! The settings every server of the account has on, those linked later too. Each server keeps a
//! copy, the newest is the account's, and the client turns them on wherever they are off.

use motile_protocol::ACCOUNT_SWITCHING_PROTOCOL;
use motile_protocol::wire::{AllServers, ComputerUse, ComputerUseState, EveryServerSetting, Request, ServerInfo};
use serde::{Deserialize, Serialize};

/// A server from this protocol on can be told to go on after limits and restarts.
const CONTINUES_FROM: u32 = 14;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug, Default)]
pub struct AllServersView {
    /// Some server can keep them; servers too old to don't.
    pub available: bool,
    pub continue_after_limits: bool,
    pub continue_after_restarts: bool,
    pub pick_account_for_new_threads: bool,
    pub switch_accounts_at_limits: bool,
    pub computer_use: bool,
    pub answer_dialogs: bool,
    pub auto_approve: bool,
    pub auto_update: bool,
}

/// The account's settings: the copy changed last.
pub fn newest<'a>(infos: impl Iterator<Item = &'a ServerInfo>) -> Option<AllServers> {
    infos.filter_map(|info| info.all_servers).max_by(|a, b| a.changed_at.total_cmp(&b.changed_at))
}

/// The settings as the clients show them: one that each of the `connected` servers has on by itself
/// is on for all of them too.
pub fn shown<'a>(all: AllServers, connected: impl Iterator<Item = &'a ServerInfo> + Clone) -> AllServers {
    let mut shown = all;
    for setting in EveryServerSetting::ALL {
        let mut own = connected.clone().filter_map(|info| is_on(info, setting)).peekable();
        shown.set(setting, all.has_on(setting) || own.peek().is_some() && own.all(|on| on));
    }
    shown
}

pub fn view(shown: Option<AllServers>) -> AllServersView {
    let Some(all) = shown else { return AllServersView::default() };
    AllServersView {
        available: true,
        continue_after_limits: all.continue_after_limits,
        continue_after_restarts: all.continue_after_restarts,
        pick_account_for_new_threads: all.pick_account_for_new_threads,
        switch_accounts_at_limits: all.switch_accounts_at_limits,
        computer_use: all.computer_use,
        answer_dialogs: all.answer_dialogs,
        auto_approve: all.auto_approve,
        auto_update: all.auto_update,
    }
}

/// `all` once the user changed what was `shown` into `wanted`: what they turned off goes off on
/// every server.
pub fn changed(all: AllServers, shown: AllServers, wanted: AllServers, now: f64) -> AllServers {
    let mut next = after(all, now);
    let changed =
        EveryServerSetting::ALL.into_iter().filter(|setting| shown.has_on(*setting) != wanted.has_on(*setting));
    for setting in changed {
        match wanted.has_on(setting) {
            true => next.set(setting, true),
            false => next.turn_off_everywhere(setting, next.changed_at),
        }
    }
    next
}

/// `all` once a server alone has `off` turned off, which leaves the others as they are. None when
/// they weren't on for every server.
pub fn without(all: AllServers, off: &[EveryServerSetting], now: f64) -> Option<AllServers> {
    if !off.iter().any(|setting| all.has_on(*setting)) {
        return None;
    }
    let mut next = after(all, now);
    for setting in off {
        next.set(*setting, false);
    }
    Some(next)
}

/// A copy newer than `all`, whose clock may have been ahead of this one.
fn after(all: AllServers, now: f64) -> AllServers {
    AllServers { changed_at: now.max(all.changed_at + 0.001), ..all }
}

/// Brings the server's settings in line with the account's, as the requests that do it will.
pub fn catch_up(info: &mut ServerInfo, all: &AllServers) -> Vec<Request> {
    let mut requests = Vec::new();
    for setting in EveryServerSetting::ALL {
        if all.has_on(setting) && is_on(info, setting) == Some(false) {
            requests.push(turn(info, setting, true));
        }
    }
    let Some(kept) = info.all_servers.filter(|kept| kept.changed_at < all.changed_at) else { return requests };
    info.all_servers = Some(*all);
    requests.push(Request::SetAllServers { settings: *all });
    let turns_off_itself = info.auto_approve.is_some();
    for setting in kept.turned_off_by(*all) {
        if is_on(info, setting) != Some(true) {
            continue;
        }
        let request = turn(info, setting, false);
        // After the copy: a server that still has the one from before would be told to turn it on again.
        if !turns_off_itself {
            requests.push(request);
        }
    }
    requests
}

/// Whether the server has the setting on, None when it is too old to.
fn is_on(info: &ServerInfo, setting: EveryServerSetting) -> Option<bool> {
    let continues = (info.protocol >= CONTINUES_FROM).then_some(info.continue_settings);
    let switching = (info.protocol >= ACCOUNT_SWITCHING_PROTOCOL).then_some(info.account_switching);
    match setting {
        EveryServerSetting::ContinueAfterLimits => continues.map(|continues| continues.after_limits),
        EveryServerSetting::ContinueAfterRestarts => continues.map(|continues| continues.after_restarts),
        EveryServerSetting::PickAccountForNewThreads => switching.map(|switching| switching.new_threads),
        EveryServerSetting::SwitchAccountsAtLimits => switching.map(|switching| switching.at_limits),
        EveryServerSetting::AnswerDialogs => info.answer_dialogs,
        EveryServerSetting::ComputerUse => info.computer_use.as_ref().map(|computer_use| computer_use.enabled),
        EveryServerSetting::AutoApprove => info.auto_approve,
        EveryServerSetting::AutoUpdate => info.auto_update,
    }
}

/// Turns the setting on or off in `info`, as the request that is returned does on the server.
fn turn(info: &mut ServerInfo, setting: EveryServerSetting, enabled: bool) -> Request {
    match setting {
        EveryServerSetting::ContinueAfterLimits => {
            info.continue_settings.after_limits = enabled;
            Request::SetContinueSettings { after_limits: Some(enabled), after_restarts: None }
        }
        EveryServerSetting::ContinueAfterRestarts => {
            info.continue_settings.after_restarts = enabled;
            Request::SetContinueSettings { after_limits: None, after_restarts: Some(enabled) }
        }
        EveryServerSetting::PickAccountForNewThreads => {
            info.account_switching.new_threads = enabled;
            Request::SetAccountSwitching { new_threads: Some(enabled), at_limits: None }
        }
        EveryServerSetting::SwitchAccountsAtLimits => {
            info.account_switching.at_limits = enabled;
            Request::SetAccountSwitching { new_threads: None, at_limits: Some(enabled) }
        }
        EveryServerSetting::AnswerDialogs => {
            info.answer_dialogs = Some(enabled);
            Request::SetAnswerDialogs { enabled }
        }
        EveryServerSetting::ComputerUse => {
            let state = if enabled { ComputerUseState::Starting } else { ComputerUseState::Off };
            info.computer_use = Some(ComputerUse { enabled, state });
            Request::SetComputerUse { enabled }
        }
        EveryServerSetting::AutoApprove => {
            info.auto_approve = Some(enabled);
            Request::SetAutoApprove { enabled }
        }
        EveryServerSetting::AutoUpdate => {
            info.auto_update = Some(enabled);
            Request::SetAutoUpdate { enabled }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use motile_protocol::wire::{AccountSwitching, ContinueSettings};

    fn info(protocol: u32, all_servers: Option<AllServers>) -> ServerInfo {
        serde_json::from_value(serde_json::json!({
            "version": "0.1.0",
            "protocol": protocol,
            "hostname": "vibe",
            "home": "/home/vibe",
            "agents": [],
            "models": [],
            "continue_settings": { "after_limits": false, "after_restarts": false },
            "computer_use": { "enabled": false, "state": { "state": "off" } },
            "answer_dialogs": false,
            "auto_approve": false,
            "auto_update": false,
            "all_servers": all_servers,
        }))
        .unwrap()
    }

    fn all(changed_at: f64) -> AllServers {
        AllServers {
            continue_after_limits: true,
            continue_after_restarts: false,
            pick_account_for_new_threads: true,
            switch_accounts_at_limits: false,
            computer_use: true,
            answer_dialogs: true,
            auto_approve: true,
            auto_update: true,
            changed_at,
            ..AllServers::default()
        }
    }

    #[test]
    fn the_copy_changed_last_is_the_accounts() {
        let infos = [info(42, Some(all(5.0))), info(42, Some(all(9.0))), info(41, None)];
        assert_eq!(newest(infos.iter()).unwrap().changed_at, 9.0);
        assert_eq!(newest([info(41, None)].iter()), None);
        assert!(!view(None).available);
    }

    #[test]
    fn a_server_with_the_settings_off_has_them_turned_on_and_keeps_the_newer_copy() {
        let mut server = info(ACCOUNT_SWITCHING_PROTOCOL, Some(AllServers::default()));
        let requests = catch_up(&mut server, &all(9.0));
        assert_eq!(requests.len(), 7);
        assert!(matches!(requests[0], Request::SetContinueSettings { after_limits: Some(true), after_restarts: None }));
        assert!(matches!(requests[1], Request::SetAccountSwitching { new_threads: Some(true), at_limits: None }));
        assert!(matches!(requests[2], Request::SetAnswerDialogs { enabled: true }));
        assert!(matches!(requests[3], Request::SetComputerUse { enabled: true }));
        assert!(matches!(requests[4], Request::SetAutoApprove { enabled: true }));
        assert!(matches!(requests[5], Request::SetAutoUpdate { enabled: true }));
        assert!(matches!(requests[6], Request::SetAllServers { settings } if settings == all(9.0)));
        assert_eq!(server.auto_update, Some(true));
        assert_eq!(server.answer_dialogs, Some(true));
        assert_eq!(server.auto_approve, Some(true));
        assert_eq!(server.continue_settings, ContinueSettings { after_limits: true, after_restarts: false });
        assert_eq!(server.account_switching, AccountSwitching { new_threads: true, at_limits: false });
        assert!(server.computer_use.as_ref().unwrap().enabled);
        assert!(catch_up(&mut server, &all(9.0)).is_empty());
    }

    #[test]
    fn a_server_too_old_to_keep_the_copy_still_has_the_settings_turned_on() {
        let mut server = info(41, None);
        let requests = catch_up(&mut server, &all(9.0));
        assert_eq!(requests.len(), 5);
        assert!(server.all_servers.is_none());
    }

    #[test]
    fn a_server_too_old_to_let_its_agents_answer_dialogs_is_not_asked_to() {
        let mut server = info(ACCOUNT_SWITCHING_PROTOCOL, Some(AllServers::default()));
        server.answer_dialogs = None;
        let requests = catch_up(&mut server, &all(9.0));
        assert!(!requests.iter().any(|request| matches!(request, Request::SetAnswerDialogs { .. })));
        assert_eq!(server.answer_dialogs, None);
    }

    #[test]
    fn a_server_too_old_to_switch_accounts_is_not_asked_to() {
        let mut server = info(ACCOUNT_SWITCHING_PROTOCOL - 1, Some(AllServers::default()));
        let requests = catch_up(&mut server, &all(9.0));
        assert!(!requests.iter().any(|request| matches!(request, Request::SetAccountSwitching { .. })));
        assert_eq!(server.account_switching, AccountSwitching::default());
    }

    #[test]
    fn a_setting_every_connected_server_has_on_shows_on_for_all_of_them() {
        let (mut one, mut other, old) = (info(42, None), info(42, None), info(41, None));
        one.auto_update = Some(true);
        let none = AllServers::default();
        assert!(!shown(none, [&one, &other].into_iter()).auto_update);
        other.auto_update = Some(true);
        assert!(shown(none, [&one, &other].into_iter()).auto_update);
        assert!(!shown(none, [].into_iter()).auto_update, "no server says");
        assert!(shown(all(9.0), [&old].into_iter()).auto_update, "turned on for those linked later too");
    }

    #[test]
    fn a_setting_turned_off_for_all_servers_goes_off_on_each_and_can_be_turned_on_again_on_one() {
        let on = all(5.0);
        let off = changed(on, on, AllServers { auto_approve: false, ..on }, 9.0);
        assert!(!off.auto_approve && off.auto_update);
        let mut server = info(ACCOUNT_SWITCHING_PROTOCOL, Some(on));
        catch_up(&mut server, &on);

        let requests = catch_up(&mut server, &off);
        assert!(
            matches!(requests[..], [Request::SetAllServers { settings }] if settings == off),
            "it turns it off itself"
        );
        assert_eq!((server.auto_approve, server.auto_update), (Some(false), Some(true)));

        server.auto_approve = Some(true);
        assert!(catch_up(&mut server, &off).is_empty());
        let later = changed(off, off, AllServers { auto_update: false, ..off }, 12.0);
        catch_up(&mut server, &later);
        assert_eq!((server.auto_approve, server.auto_update), (Some(true), Some(false)), "only what went off since");
    }

    #[test]
    fn a_server_too_old_to_turn_settings_off_itself_is_told_to_after_it_keeps_the_copy() {
        let on = all(5.0);
        let mut server = info(ACCOUNT_SWITCHING_PROTOCOL, Some(on));
        server.auto_approve = None;
        catch_up(&mut server, &on);
        let off = changed(on, on, AllServers { computer_use: false, ..on }, 9.0);
        let requests = catch_up(&mut server, &off);
        assert!(matches!(requests[..], [Request::SetAllServers { .. }, Request::SetComputerUse { enabled: false }]));
    }

    #[test]
    fn a_setting_one_server_turns_off_stays_on_on_the_others() {
        let on = all(5.0);
        let mut other = info(ACCOUNT_SWITCHING_PROTOCOL, Some(on));
        catch_up(&mut other, &on);
        let without_one = without(on, &[EveryServerSetting::AutoApprove], 9.0).unwrap();
        assert!(!without_one.auto_approve);
        catch_up(&mut other, &without_one);
        assert_eq!(other.auto_approve, Some(true));
        assert_eq!(without(without_one, &[EveryServerSetting::AutoApprove], 12.0), None);
    }

    #[test]
    fn a_change_is_newer_than_a_copy_from_a_clock_that_is_ahead() {
        let on = all(100.0);
        assert!(changed(on, on, AllServers::default(), 9.0).changed_at > 100.0);
    }
}
