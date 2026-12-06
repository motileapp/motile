//! Telling the servers that update themselves of a release the client found, so they install it now
//! rather than at their next look.

use motile_protocol::RELEASES_PROTOCOL;
use motile_protocol::wire::ServerInfo;

/// Whether the server updates itself, can be told of a release, and runs an older version than
/// `latest`.
pub fn should_tell(info: &ServerInfo, latest: &str) -> bool {
    info.protocol >= RELEASES_PROTOCOL && info.auto_update == Some(true) && is_older(&info.version, latest)
}

/// Whether `version` comes before `than`, part by part: "0.1.99" before "0.1.100".
pub(crate) fn is_older(version: &str, than: &str) -> bool {
    let parts = |text: &str| text.split('.').map(|part| part.parse::<u64>().unwrap_or(0)).collect::<Vec<_>>();
    parts(version) < parts(than)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn info(version: &str, protocol: u32, auto_update: bool) -> ServerInfo {
        serde_json::from_value(serde_json::json!({
            "version": version,
            "protocol": protocol,
            "hostname": "vibe",
            "home": "/home/vibe",
            "agents": [],
            "models": [],
            "auto_update": auto_update,
        }))
        .unwrap()
    }

    #[test]
    fn only_a_server_behind_that_updates_itself_and_can_hear_it_is_told() {
        assert!(should_tell(&info("0.1.99", RELEASES_PROTOCOL, true), "0.1.100"));
        assert!(!should_tell(&info("0.1.100", RELEASES_PROTOCOL, true), "0.1.100"), "it has it");
        assert!(!should_tell(&info("0.1.101", RELEASES_PROTOCOL, true), "0.1.100"), "it is past it");
        assert!(!should_tell(&info("0.1.99", RELEASES_PROTOCOL, false), "0.1.100"), "it updates by hand");
        assert!(!should_tell(&info("0.1.99", RELEASES_PROTOCOL - 1, true), "0.1.100"), "it wouldn't understand");
    }
}
