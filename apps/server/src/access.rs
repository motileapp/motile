//! Which devices may connect: the clients linked to the server's account, as listed by the auth
//! server, the account's gateway, which the server's agents may reach, and the account's other
//! servers, which command each other's agents along the links the account has and within its server
//! groups. The list is kept on
//! disk so the server still accepts its clients while the auth server is unreachable.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use motile_protocol::auth_api::{DeviceKind, Me, ServerLink, device_name};
use motile_protocol::auth_client::AuthClient;
use motile_protocol::identity::DeviceKey;
use motile_protocol::server_groups::{self, ServerGroup};
use serde::{Deserialize, Serialize};
use tokio::sync::{Mutex, RwLock, watch};

use crate::agents::environment::Environment;

const REFRESH_EVERY: Duration = Duration::from_secs(60);
const MIN_REFRESH_GAP: Duration = Duration::from_secs(5);

pub struct Access {
    /// Keys given on the command line.
    fixed: HashSet<String>,
    linked: RwLock<HashSet<String>>,
    /// The servers the account deleted completely, whose copies this server drops.
    deleted: RwLock<HashSet<String>>,
    /// The servers the account unlinked, whose bots another server may take over.
    removed: RwLock<HashSet<String>>,
    /// The auth server said this server is no longer the account's, so that it runs no routine
    /// and backs nothing up beside the server its bots were taken to.
    unlinked: std::sync::atomic::AtomicBool,
    /// The account's servers, this one too, and the ones it unlinked, by key.
    servers: RwLock<HashMap<String, Named>>,
    /// The account's servers now, this one too, by key.
    current: RwLock<HashMap<String, Named>>,
    /// Which of the account's servers command which.
    links: RwLock<Vec<ServerLink>>,
    /// The account's server groups, whose members command each other.
    groups: std::sync::RwLock<Vec<ServerGroup>>,
    /// The key of the account's gateway, while it has one.
    gateway: watch::Sender<Option<String>>,
    /// The account's own relay, while it has one.
    relay: watch::Sender<Option<String>>,
    account: Option<AccountAccess>,
}

struct AccountAccess {
    auth: AuthClient,
    key: DeviceKey,
    cache: PathBuf,
    last_refresh: Mutex<Option<Instant>>,
    name: Option<String>,
}

pub struct AccountSource {
    pub auth_url: String,
    pub key: DeviceKey,
    /// Where the account's list is kept between runs.
    pub cache: PathBuf,
    /// The name given with `setup --name`; `None` follows the machine's hostname.
    pub name: Option<String>,
}

impl Access {
    pub fn new(fixed: Vec<String>, account: Option<AccountSource>) -> Arc<Self> {
        let cached = account.as_ref().map(|account| read_listed(&account.cache)).unwrap_or_default();
        let account = account.map(|account| AccountAccess {
            auth: AuthClient::new(&account.auth_url),
            key: account.key,
            cache: account.cache,
            last_refresh: Mutex::default(),
            name: account.name,
        });
        Arc::new(Self {
            fixed: fixed.into_iter().collect(),
            linked: RwLock::new(cached.clients),
            deleted: RwLock::default(),
            removed: RwLock::default(),
            unlinked: std::sync::atomic::AtomicBool::new(cached.unlinked),
            servers: RwLock::default(),
            current: RwLock::new(cached.servers),
            links: RwLock::new(cached.links),
            groups: std::sync::RwLock::default(),
            gateway: watch::Sender::new(cached.gateway),
            relay: watch::Sender::new(cached.relay),
            account,
        })
    }

    pub async fn allows(&self, public_key: &str) -> bool {
        if self.is_listed(public_key).await {
            return true;
        }
        // It may have been linked a moment ago, or the initial refresh at startup may still be in
        // flight. Waiting on the refresh lock avoids refusing a client before the first list lands.
        self.refresh_if_stale().await;
        self.is_listed(public_key).await
    }

    /// This server's own key, when it belongs to an account.
    pub fn own_key(&self) -> Option<String> {
        self.account.as_ref().map(|account| account.key.public())
    }

    /// Whether the device is allowed as far as the server knows right now.
    pub async fn is_listed(&self, public_key: &str) -> bool {
        self.fixed.contains(public_key) || self.linked.read().await.contains(public_key)
    }

    pub async fn deleted(&self) -> Vec<String> {
        self.deleted.read().await.iter().cloned().collect()
    }

    /// The account's servers and the ones it unlinked, as the auth server last listed them; empty
    /// until it answered.
    pub async fn servers(&self) -> HashMap<String, Named> {
        self.servers.read().await.clone()
    }

    #[cfg(test)]
    pub async fn list_servers(&self, servers: HashMap<String, Named>) {
        *self.servers.write().await = servers;
    }

    /// The account's servers now, this one too, by key.
    pub async fn account_servers(&self) -> HashMap<String, Named> {
        self.current.read().await.clone()
    }

    /// Whether the account has this server as always on, as far as this one knows.
    pub async fn is_always_on(&self) -> bool {
        let Some(own) = self.own_key() else { return false };
        self.current.read().await.get(&own).is_some_and(|named| !named.sometimes_off)
    }

    /// Whether the device is one of the account's servers, asking the auth server again, at most
    /// every few seconds, when it isn't as far as this one knows.
    pub async fn allows_server(&self, public_key: &str) -> bool {
        if self.current.read().await.contains_key(public_key) {
            return true;
        }
        self.refresh_if_stale().await;
        self.current.read().await.contains_key(public_key)
    }

    /// The account's links, with the members of each group linked both ways.
    pub async fn links(&self) -> Vec<ServerLink> {
        server_groups::with_members_linked(&self.links.read().await, &self.groups())
    }

    /// Whether the agents of `from` may command `to`: a link says so, or they share a group.
    pub async fn links_to(&self, from: &str, to: &str) -> bool {
        self.links.read().await.iter().any(|link| link.from == from && link.to == to)
            || server_groups::together(&self.groups(), from, to)
    }

    pub fn set_groups(&self, groups: Vec<ServerGroup>) {
        *self.groups.write().unwrap_or_else(|poisoned| poisoned.into_inner()) = groups;
    }

    fn groups(&self) -> Vec<ServerGroup> {
        self.groups.read().unwrap_or_else(|poisoned| poisoned.into_inner()).clone()
    }

    /// The account's servers and links, as the auth server lists them. A server with no account
    /// keeps what it is given here.
    pub async fn set_links(&self, servers: HashMap<String, Named>, links: Vec<ServerLink>) {
        *self.current.write().await = servers;
        *self.links.write().await = links;
    }

    pub async fn is_deleted(&self, public_key: &str) -> bool {
        self.deleted.read().await.contains(public_key)
    }

    pub async fn is_removed(&self, public_key: &str) -> bool {
        if self.removed.read().await.contains(public_key) {
            return true;
        }
        self.refresh_if_stale().await;
        self.removed.read().await.contains(public_key)
    }

    /// Waits until the account was asked once since the server started, or failed to answer.
    pub async fn settled(&self) {
        self.refresh_if_stale().await;
    }

    pub fn is_unlinked(&self) -> bool {
        self.unlinked.load(std::sync::atomic::Ordering::Relaxed)
    }

    pub fn gateway(&self) -> Option<String> {
        self.gateway.borrow().clone()
    }

    /// Follows the key of the account's gateway.
    pub fn watch_gateway(&self) -> watch::Receiver<Option<String>> {
        self.gateway.subscribe()
    }

    pub fn set_gateway(&self, key: Option<String>) {
        self.gateway.send_if_modified(|kept| {
            let changed = *kept != key;
            *kept = key;
            changed
        });
    }

    /// The account's own relay as last known.
    pub fn relay(&self) -> Option<String> {
        self.relay.borrow().clone()
    }

    /// Follows the account's own relay.
    pub fn watch_relay(&self) -> watch::Receiver<Option<String>> {
        self.relay.subscribe()
    }

    /// The auth server and the key the server signs its requests with, when it has an account.
    pub fn auth(&self) -> Option<(&AuthClient, &DeviceKey)> {
        self.account.as_ref().map(|account| (&account.auth, &account.key))
    }

    /// What the account calls this server: the name it was given, or its machine's hostname now.
    pub fn name(&self) -> String {
        self.account.as_ref().and_then(|account| account.name.clone()).unwrap_or_else(Environment::hostname)
    }

    /// Waits for any in-flight refresh and asks the auth server again if the last completed
    /// refresh is older than `MIN_REFRESH_GAP`.
    async fn refresh_if_stale(&self) {
        self.refresh_inner(false).await;
    }

    /// Asks the auth server which clients, servers, links and gateway belong to the account.
    pub async fn refresh(&self) {
        self.refresh_inner(true).await;
    }

    /// Asks the auth server again now. Whether it answered.
    pub async fn checked(&self) -> bool {
        self.refresh_inner(true).await
    }

    async fn refresh_inner(&self, force: bool) -> bool {
        let Some(account) = &self.account else { return true };
        let mut last = account.last_refresh.lock().await;
        if !force && last.is_some_and(|at| at.elapsed() < MIN_REFRESH_GAP) {
            return true;
        }

        let mut me = match account.auth.me(&account.key).await {
            Ok(me) => me,
            Err(error) => {
                *last = Some(Instant::now());
                tracing::warn!("couldn't refresh the account's devices: {error:#}");
                return false;
            }
        };
        if me.user.is_none() {
            tracing::warn!("this server is no longer linked to an account; no client may connect");
        }
        self.unlinked.store(me.user.is_none(), std::sync::atomic::Ordering::Relaxed);
        self.keep_named(account, &mut me).await;
        *self.deleted.write().await = me.deleted.into_iter().collect();
        *self.removed.write().await = me.removed.iter().map(|removed| removed.public_key.clone()).collect();
        let servers = me.devices.iter().filter(|device| device.kind == DeviceKind::Server);
        let mut named: HashMap<String, Named> = servers
            .map(|device| {
                let named = Named {
                    name: device.name.clone(),
                    platform: device.platform.clone(),
                    sometimes_off: device.sometimes_off,
                };
                (device.public_key.clone(), named)
            })
            .collect();
        let current = named.clone();
        for removed in &me.removed {
            named.insert(
                removed.public_key.clone(),
                Named { name: removed.name.clone(), platform: removed.platform.clone(), sometimes_off: false },
            );
        }
        *self.servers.write().await = named;
        let keys_of = |kind: DeviceKind| {
            let devices = me.devices.iter().filter(move |device| device.kind == kind);
            devices.map(|device| device.public_key.clone())
        };
        let listed = Listed {
            clients: keys_of(DeviceKind::Client).collect(),
            gateway: keys_of(DeviceKind::Gateway).next(),
            relay: me.relay.clone(),
            servers: current,
            links: me.links.clone(),
            unlinked: me.user.is_none(),
        };
        if let Ok(text) = serde_json::to_string(&listed) {
            let _ = std::fs::write(&account.cache, text);
        }
        *self.linked.write().await = listed.clients;
        self.set_links(listed.servers, listed.links).await;
        self.set_gateway(listed.gateway);
        self.relay.send_if_modified(|kept| {
            let changed = *kept != listed.relay;
            *kept = listed.relay;
            changed
        });
        *last = Some(Instant::now());
        true
    }

    /// Renames this server on the auth server when the account calls it otherwise, as once its
    /// machine was renamed.
    async fn keep_named(&self, account: &AccountAccess, me: &mut Me) {
        let own = account.key.public();
        let Some(device) = me.devices.iter_mut().find(|device| device.public_key == own) else { return };
        let name = device_name(&self.name());
        if device.name == name {
            return;
        }
        match account.auth.set_name(&account.key, &name).await {
            Ok(()) => {
                tracing::info!(from = device.name, to = name, "renamed this server as its machine is named");
                device.name = name;
            }
            Err(error) => tracing::warn!("couldn't rename this server to {name}: {error:#}"),
        }
    }

    pub fn keep_fresh(self: &Arc<Self>) {
        if self.account.is_none() {
            return;
        }
        let access = self.clone();
        tokio::spawn(async move {
            loop {
                access.refresh().await;
                tokio::time::sleep(REFRESH_EVERY).await;
            }
        });
    }
}

/// A server as the account names it.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Named {
    pub name: String,
    pub platform: String,
    /// Off some of the time, as a machine that sleeps.
    #[serde(default)]
    pub sometimes_off: bool,
}

/// The account's devices as the auth server last listed them.
#[derive(Serialize, Deserialize, Default, PartialEq, Debug)]
struct Listed {
    clients: HashSet<String>,
    gateway: Option<String>,
    #[serde(default)]
    relay: Option<String>,
    #[serde(default)]
    servers: HashMap<String, Named>,
    #[serde(default)]
    links: Vec<ServerLink>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    unlinked: bool,
}

fn read_listed(file: &std::path::Path) -> Listed {
    let text = std::fs::read_to_string(file).unwrap_or_default();
    if let Ok(listed) = serde_json::from_str(&text) {
        return listed;
    }
    // Up to 0.1.267 the file only listed the clients.
    Listed { clients: serde_json::from_str(&text).unwrap_or_default(), ..Listed::default() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_kept_list_is_read_with_its_gateway_and_from_before_it_had_one() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("account-keys.json");
        std::fs::write(&file, r#"["client-a"]"#).unwrap();
        assert_eq!(read_listed(&file), Listed { clients: HashSet::from(["client-a".into()]), ..Listed::default() });
        std::fs::write(&file, r#"{"clients":["client-a"],"gateway":"gateway-key"}"#).unwrap();
        assert_eq!(read_listed(&file).gateway.as_deref(), Some("gateway-key"));
        assert_eq!(read_listed(&folder.path().join("missing.json")), Listed::default());
    }

    #[tokio::test]
    async fn a_server_is_always_on_unless_its_account_has_it_as_sometimes_on() {
        let folder = tempfile::tempdir().unwrap();
        let cache = folder.path().join("account-keys.json");
        for (listed, always_on) in [(Some(false), true), (Some(true), false), (None, false)] {
            let key = DeviceKey::generate();
            let named = |sometimes_off| Named { name: "studio".into(), platform: "macos".into(), sometimes_off };
            let servers = listed.map(|sometimes_off| (key.public(), named(sometimes_off))).into_iter().collect();
            std::fs::write(&cache, serde_json::to_string(&Listed { servers, ..Listed::default() }).unwrap()).unwrap();
            let auth_url = "http://127.0.0.1:1".into();
            let access = Access::new(vec![], Some(AccountSource { auth_url, key, cache: cache.clone(), name: None }));
            assert_eq!(access.is_always_on().await, always_on, "{listed:?}");
        }
        assert!(!Access::new(vec![], None).is_always_on().await);
    }

    #[tokio::test]
    async fn allows_waits_for_an_in_flight_refresh_instead_of_refusing_a_new_client() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};

        let server_key = DeviceKey::generate();
        let client_key = DeviceKey::generate();
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let body = serde_json::json!({
            "user": {"email": "ann@example.com", "name": null, "picture": null},
            "devices": [
                {"public_key": server_key.public(), "kind": "server", "name": "studio", "platform": "macos", "created_at": 1.0},
                {"public_key": client_key.public(), "kind": "client", "name": "Mac", "platform": "macos", "created_at": 1.0},
            ],
        })
        .to_string();
        let started = Arc::new(tokio::sync::Notify::new());
        let release = Arc::new(tokio::sync::Notify::new());
        let (started_in, release_in) = (started.clone(), release.clone());
        tokio::spawn(async move {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 2048];
            let _ = stream.read(&mut request).await;
            started_in.notify_one();
            release_in.notified().await;
            let reply = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                body.len()
            );
            let _ = stream.write_all(reply.as_bytes()).await;
        });

        let folder = tempfile::tempdir().unwrap();
        let source = AccountSource {
            auth_url: format!("http://{address}"),
            key: server_key,
            cache: folder.path().join("account-keys.json"),
            name: Some("studio".into()),
        };
        let access = Access::new(vec![], Some(source));
        let refreshing = tokio::spawn({
            let access = access.clone();
            async move { access.refresh().await }
        });
        started.notified().await;
        let checking = tokio::spawn({
            let access = access.clone();
            let key = client_key.public();
            async move { access.allows(&key).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!checking.is_finished(), "allows must wait for the in-flight refresh");
        release.notify_one();
        refreshing.await.unwrap();
        assert!(checking.await.unwrap());
    }
}
