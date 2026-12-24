//! The updates clients ask for while another server of the account is off: kept here until that
//! server is back, then handed to it.

use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use motile_protocol::error_text;
use motile_protocol::link::{LinkReply, LinkRequest};

use super::Hub;
use crate::links::Links;

/// How long a server that hasn't had its update yet is left before it is tried again.
const RETRY: Duration = Duration::from_secs(60);
/// How long each other server is given to hear that this one has started, and how long after each
/// try that didn't reach it the next is: the network often isn't up the moment a machine wakes.
const BACK_WITHIN: Duration = Duration::from_secs(20);
const BACK_TRIES: [Duration; 4] =
    [Duration::ZERO, Duration::from_secs(3), Duration::from_secs(10), Duration::from_secs(30)];
/// How often the server looks whether its machine slept, and by how much the wall clock must have
/// run ahead of the server's own time for it to have.
const WAKE_CHECK: Duration = Duration::from_secs(5);
const SLEPT_AFTER: Duration = Duration::from_secs(10);

impl Hub {
    /// Keeps an update to `version` for `server` until it is back.
    pub fn queue_update(&self, server: &str, version: &str) -> anyhow::Result<()> {
        self.store.queue_update(server, version)?;
        self.refresh_queued_updates();
        self.announce_server();
        self.updates_due.notify_one();
        Ok(())
    }

    pub fn cancel_queued_update(&self, server: &str) -> anyhow::Result<()> {
        self.store.forget_queued_update(server, None)?;
        self.refresh_queued_updates();
        self.announce_server();
        Ok(())
    }

    /// Hands the kept updates to their servers: at once, when one says it is back, and every
    /// `RETRY` while one can't be reached or its update failed.
    pub(super) async fn deliver_queued_updates(self: Arc<Self>, links: Arc<Links>) {
        loop {
            let kept = self.queued_updates();
            for update in &kept {
                let request = LinkRequest::Update { version: update.version.clone() };
                match links.request(&update.server, &request).await {
                    Ok(LinkReply::Ok) => {
                        if self.store.forget_queued_update(&update.server, Some(&update.version)).unwrap_or(false) {
                            self.refresh_queued_updates();
                            self.announce_server();
                        }
                    }
                    Ok(LinkReply::Error { message }) => {
                        tracing::warn!(server = update.server, "a queued update failed: {message}");
                    }
                    Ok(other) => tracing::warn!(server = update.server, "a queued update was answered {other:?}"),
                    Err(error) => tracing::debug!(server = update.server, "a queued update waits: {error:#}"),
                }
            }
            if self.queued_updates().is_empty() {
                self.updates_due.notified().await;
                continue;
            }
            tokio::select! {
                _ = tokio::time::sleep(RETRY) => {}
                _ = self.updates_due.notified() => {}
            }
        }
    }

    /// Tells the account's other servers that this one has started, so that what they keep for it
    /// comes now and their clients dial it at once.
    pub(super) async fn say_back(links: Arc<Links>) {
        let me = links.me().to_string();
        for key in links.access.account_servers().await.into_keys().filter(|key| *key != me) {
            let links = links.clone();
            tokio::spawn(async move {
                for wait in BACK_TRIES {
                    tokio::time::sleep(wait).await;
                    let told = tokio::time::timeout(BACK_WITHIN, links.request(&key, &LinkRequest::Back)).await;
                    if matches!(told, Ok(Ok(LinkReply::Ok))) {
                        return;
                    }
                }
            });
        }
    }

    /// Says the server is back each time its machine wakes from sleep, which the server's own time
    /// doesn't count while the wall clock does.
    pub(super) async fn say_back_on_wake(links: Arc<Links>) {
        let mut last = (Instant::now(), SystemTime::now());
        loop {
            tokio::time::sleep(WAKE_CHECK).await;
            let now = (Instant::now(), SystemTime::now());
            let ran = now.0 - last.0;
            let passed = now.1.duration_since(last.1).unwrap_or_default();
            last = now;
            if passed > ran + SLEPT_AFTER {
                tracing::info!(slept_secs = (passed - ran).as_secs(), "the machine woke; telling the other servers");
                Self::say_back(links.clone()).await;
            }
        }
    }

    /// Answers a server that hands this one its update, or says it is back: the clients hear of it
    /// with the server's info and dial it at once.
    pub(super) async fn hear_update(self: &Arc<Self>, from: &str, request: &LinkRequest) -> Option<LinkReply> {
        match request {
            LinkRequest::Update { version } => Some(match crate::serve::update_to(self.clone(), version).await {
                Ok(()) => LinkReply::Ok,
                Err(error) => LinkReply::Error { message: error_text(&error) },
            }),
            LinkRequest::Back => {
                self.servers_back
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner())
                    .insert(from.to_string(), motile_protocol::now());
                self.announce_server();
                self.updates_due.notify_one();
                self.moved_media_due.notify_one();
                if let Some(links) = self.links() {
                    tokio::spawn(self.clone().check_remote_agents(links, Some(from.to_string())));
                }
                Some(LinkReply::Ok)
            }
            _ => None,
        }
    }
}
