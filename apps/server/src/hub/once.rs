//! Calls an agent or another server makes with an id of its own, run once: the id is taken before
//! the call does anything, a call that comes again with it waits for the first and is answered as
//! it was, and a server that stopped while one ran never runs it again.

use std::future::Future;
use std::time::{Duration, Instant};

use anyhow::bail;
use motile_protocol::now;
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::Hub;
use crate::store::Reserved;

/// How often a call that came again looks whether the first one has ended.
const POLL: Duration = Duration::from_millis(250);
const UNKNOWN: &str = "A call with this id was made before, and how it ended isn't known: the server may have \
     restarted while it ran. Look at the threads before you try again with a new id.";

impl Hub {
    /// Takes `id` of `sender` for the call that runs now: `None` when it is this call's to run, or
    /// the reply the call with that id gave. Waits up to `wait` for one that still runs.
    pub(super) async fn take_once(&self, sender: &str, id: &str, wait: Duration) -> anyhow::Result<Option<String>> {
        let asked = Instant::now();
        loop {
            match self.store.reserve_request(sender, id, now())? {
                Reserved::New => return Ok(None),
                Reserved::Done(Some(reply)) => return Ok(Some(reply)),
                Reserved::Done(None) => bail!(UNKNOWN),
                Reserved::Running if asked.elapsed() >= wait => bail!(UNKNOWN),
                Reserved::Running => tokio::time::sleep(POLL).await,
            }
        }
    }

    /// Keeps the reply of the call with `id`, which a call that comes again with it gets.
    pub(super) fn keep_once(&self, sender: &str, id: &str, reply: &str) {
        if let Err(error) = self.store.finish_request(sender, id, reply) {
            tracing::error!(sender, "couldn't keep a call's reply: {error:#}");
        }
    }

    /// Lets go of `id` for a call that did nothing, so that it runs when it comes again.
    pub(super) fn let_go_once(&self, sender: &str, id: &str) {
        if let Err(error) = self.store.release_request(sender, id) {
            tracing::error!(sender, "couldn't let go of a call's id: {error:#}");
        }
    }

    /// Runs `call` once for `id` of `sender`, and answers a call that comes again with its reply.
    pub(super) async fn run_once<T, F>(&self, sender: &str, id: &str, wait: Duration, call: F) -> anyhow::Result<T>
    where
        T: Serialize + DeserializeOwned,
        F: Future<Output = T>,
    {
        if let Some(reply) = self.take_once(sender, id, wait).await? {
            return Ok(serde_json::from_str(&reply)?);
        }
        let reply = call.await;
        self.keep_once(sender, id, &serde_json::to_string(&reply)?);
        Ok(reply)
    }
}
