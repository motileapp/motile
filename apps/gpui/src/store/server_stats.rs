//! What a server's machine does, for the dropdown its line in the sidebar or its chip in a message
//! opens.

use std::collections::HashMap;
use std::sync::LazyLock;

use motile_core::api::Command;
use motile_core::server_stats::{StatsView, placeholder};

use super::Store;

#[derive(Clone, PartialEq, Debug)]
pub enum ShownStats {
    Loading,
    Shown(StatsView),
    /// The server can't say.
    Unknown,
}

static LOADING_VIEW: LazyLock<StatsView> = LazyLock::new(|| placeholder("Loading"));
static UNKNOWN_VIEW: LazyLock<StatsView> = LazyLock::new(|| placeholder("Unknown"));

impl ShownStats {
    /// The machine, or the rows with nothing in them while it loads or once it can't, so that
    /// nothing moves when the stats come.
    pub fn view(&self) -> &StatsView {
        match self {
            ShownStats::Shown(stats) => stats,
            ShownStats::Loading => &LOADING_VIEW,
            ShownStats::Unknown => &UNKNOWN_VIEW,
        }
    }
}

static LOADING: ShownStats = ShownStats::Loading;

/// The server whose dropdown is open, whether its chip in a message opened it rather than its line
/// in the sidebar, and what each server's dropdown last showed.
#[derive(Default)]
pub struct ServerStats {
    open: Option<String>,
    from_chip: bool,
    shown: HashMap<String, ShownStats>,
}

impl ServerStats {
    pub fn open_server(&self) -> Option<&str> {
        self.open.as_deref()
    }

    /// The server whose dropdown hangs from its line in the sidebar.
    pub fn line_server(&self) -> Option<&str> {
        self.open.as_deref().filter(|_| !self.from_chip)
    }

    /// The server whose dropdown hangs from its chip in a message.
    pub fn chip_server(&self) -> Option<&str> {
        self.open.as_deref().filter(|_| self.from_chip)
    }

    pub fn of(&self, server_id: &str) -> &ShownStats {
        self.shown.get(server_id).unwrap_or(&LOADING)
    }

    /// Opens the server's dropdown, which shows what it last showed until the server answers.
    /// Answers the server whose dropdown it closed for it.
    fn open(&mut self, server_id: &str, from_chip: bool) -> Option<String> {
        self.from_chip = from_chip;
        let closed = self.open.replace(server_id.to_string()).filter(|closed| closed != server_id);
        if !matches!(self.shown.get(server_id), Some(ShownStats::Shown(_))) {
            self.shown.insert(server_id.to_string(), ShownStats::Loading);
        }
        closed
    }

    fn close(&mut self) -> Option<String> {
        self.open.take()
    }

    /// Takes what a server's machine does, or that it can't be shown, while its dropdown is open.
    fn apply(&mut self, server_id: String, stats: Option<StatsView>) {
        if self.open.as_deref() != Some(server_id.as_str()) {
            return;
        }
        self.shown.insert(server_id, stats.map_or(ShownStats::Unknown, ShownStats::Shown));
    }
}

impl Store {
    /// Opens the server's dropdown, from its chip in a message or its line in the sidebar, and
    /// follows its machine while it is open.
    pub fn open_stats(&mut self, server_id: &str, from_chip: bool) {
        let watched = self.server_stats.open_server() == Some(server_id);
        let closed = self.server_stats.open(server_id, from_chip);
        if watched {
            return;
        }
        if let Some(closed) = closed {
            self.send(Command::WatchServerStats { server_id: closed, on: false });
        }
        self.send(Command::WatchServerStats { server_id: server_id.to_string(), on: true });
    }

    pub fn close_stats(&mut self) {
        let Some(closed) = self.server_stats.close() else { return };
        self.send(Command::WatchServerStats { server_id: closed, on: false });
    }

    pub(super) fn apply_server_stats(&mut self, server_id: String, stats: Option<StatsView>) {
        self.server_stats.apply(server_id, stats);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stats(uptime: &str) -> StatsView {
        StatsView { uptime: uptime.into(), rows: Vec::new() }
    }

    #[test]
    fn a_dropdown_opened_again_shows_its_last_stats_until_new_ones_come() {
        let mut watched = ServerStats::default();
        watched.open("a", false);
        assert_eq!(watched.of("a"), &ShownStats::Loading);
        watched.apply("a".into(), Some(stats("1h")));
        watched.close();
        watched.apply("a".into(), Some(stats("2h")));
        assert_eq!(watched.of("a").view().uptime, "1h");
        watched.open("a", false);
        assert_eq!(watched.of("a").view().uptime, "1h");
        watched.apply("a".into(), Some(stats("3h")));
        assert_eq!(watched.of("a").view().uptime, "3h");
    }

    #[test]
    fn a_failed_dropdown_loads_again_and_another_server_closes_it() {
        let mut watched = ServerStats::default();
        watched.open("a", false);
        watched.apply("a".into(), None);
        assert_eq!(watched.of("a").view().uptime, "Unknown");
        assert_eq!(watched.open("b", false), Some("a".into()));
        assert_eq!(watched.open("a", false), Some("b".into()));
        assert_eq!(watched.of("a").view().uptime, "Loading");
        assert_eq!(watched.open("a", false), None);
        assert_eq!(watched.close(), Some("a".into()));
    }

    #[test]
    fn a_chip_and_a_line_take_the_dropdown_from_each_other() {
        let mut watched = ServerStats::default();
        watched.open("a", true);
        assert_eq!((watched.chip_server(), watched.line_server()), (Some("a"), None));
        assert_eq!(watched.open("a", false), None);
        assert_eq!((watched.chip_server(), watched.line_server()), (None, Some("a")));
    }
}
