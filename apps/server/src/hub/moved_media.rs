//! The images, videos and files of a thread that moved from another server. The move doesn't wait
//! for them: the server the thread moved to fetches them behind it, the small ones of the latest
//! messages first, and at once the one a client asks for, passed on while it comes. The server it
//! moved from keeps them until then, even once the thread is deleted there.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, MutexGuard};
use std::time::Duration;

use anyhow::{Context, bail};
use iroh::endpoint::{RecvStream, SendStream};
use motile_protocol::frame::{read_frame, write_frame};
use motile_protocol::link::{LinkReply, LinkRequest};
use motile_protocol::media::MAX_SIZE;
use tokio::io::{AsyncReadExt, AsyncWrite};
use tokio::sync::watch;
use tokio::task::JoinSet;
use tokio::time::{Instant, timeout};

use super::Hub;
use super::linked::TryAgain;
use crate::store::DueMedia;

/// How many files are fetched at once that nobody waits for, and how many of them may be large.
const FETCHED_AT_ONCE: usize = 4;
const LARGE_AT_ONCE: usize = 2;
const FIRST_RETRY: Duration = Duration::from_secs(1);
const LAST_RETRY: Duration = Duration::from_secs(300);
/// A little longer than dialling a server takes at most.
const ANSWER_WITHIN: Duration = Duration::from_secs(15);
const STALLED_AFTER: Duration = Duration::from_secs(30);
const CHUNK: usize = 64 * 1024;
/// Behind everything else on the connection between the servers, such as their agents' calls.
const NOT_URGENT: i32 = -1;

pub(super) type ComingMedia = HashMap<String, watch::Receiver<Coming>>;

/// How far a file is on its way here.
#[derive(Clone, Debug, PartialEq)]
pub enum Coming {
    Asked,
    /// `received` of its bytes are in `file`.
    Arriving {
        file: PathBuf,
        size: u64,
        received: u64,
    },
    Here,
    Failed(NotCome),
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum NotCome {
    /// Its server can't be reached.
    Unreached,
    /// Its server can't send this one now, or it couldn't be kept.
    Later,
    /// Its server doesn't have it, or not as it was.
    Gone,
}

/// What the files that nobody waits for leave alone until the next retry.
#[derive(Default)]
struct Held {
    /// The files being fetched, and whether each is large.
    fetching: HashMap<String, bool>,
    later: HashSet<String>,
    unreached: HashSet<String>,
}

impl Held {
    fn takes(&self, due: &DueMedia) -> bool {
        let large = self.fetching.values().filter(|large| **large).count();
        !self.fetching.contains_key(&due.id)
            && !self.later.contains(&due.id)
            && !self.unreached.contains(&due.server)
            && !(due.large && large >= LARGE_AT_ONCE)
    }

    fn release(&mut self) {
        self.later.clear();
        self.unreached.clear();
    }
}

impl Hub {
    /// Fetches the files that are due, for as long as the server runs.
    pub(super) async fn fetch_moved_media(self: Arc<Self>) {
        let mut held = Held::default();
        let mut fetching = JoinSet::new();
        let (mut retry, mut retry_at) = (FIRST_RETRY, None);
        loop {
            while fetching.len() < FETCHED_AT_ONCE
                && let Some(due) = self.next_media(&held)
            {
                held.fetching.insert(due.id.clone(), due.large);
                let mut coming = self.fetch_media(&due, false);
                fetching.spawn(async move {
                    let ended = coming.wait_for(|coming| matches!(coming, Coming::Here | Coming::Failed(_))).await;
                    let ended = ended.map_or(Coming::Failed(NotCome::Later), |ended| ended.clone());
                    (due, ended)
                });
            }
            let next_try = retry_at.unwrap_or_else(Instant::now);
            tokio::select! {
                Some(Ok((due, ended))) = fetching.join_next() => {
                    held.fetching.remove(&due.id);
                    match ended {
                        Coming::Failed(NotCome::Unreached) => held.unreached.insert(due.server),
                        Coming::Failed(NotCome::Later) => held.later.insert(due.id),
                        _ => continue,
                    };
                    retry_at.get_or_insert_with(|| Instant::now() + retry);
                }
                () = self.moved_media_due.notified() => {
                    held.release();
                    (retry, retry_at) = (FIRST_RETRY, None);
                }
                () = tokio::time::sleep_until(next_try), if retry_at.is_some() => {
                    held.release();
                    (retry, retry_at) = ((retry * 2).min(LAST_RETRY), None);
                }
            }
        }
    }

    fn next_media(&self, held: &Held) -> Option<DueMedia> {
        self.store.next_due_media(|due| held.takes(due)).unwrap_or_else(|error| {
            tracing::warn!("couldn't read which files of moved threads are due: {error:#}");
            None
        })
    }

    /// The file on its way here, for a client that asks for it, once its server sends it. `None`
    /// when it isn't due, can't come now or is here meanwhile.
    pub async fn media_arriving(self: &Arc<Self>, id: &str) -> Option<Arriving> {
        let due = self.store.media_due(id).ok().flatten()?;
        let mut coming = self.fetch_media(&due, true);
        coming.wait_for(|coming| *coming != Coming::Asked).await.ok()?;
        Arriving::follow(coming).await
    }

    /// Why the file isn't here yet, for the user, while it is due.
    pub async fn why_media_waits(&self, id: &str) -> Option<String> {
        let due = self.store.media_due(id).ok().flatten()?;
        let name = self.server_name(&*self.links()?, &due.server).await;
        Some(format!("This is still on {name}, which can't be reached. Try again when {name} is online."))
    }

    /// Asks the server it is on for the file, unless it comes already.
    fn fetch_media(self: &Arc<Self>, due: &DueMedia, urgent: bool) -> watch::Receiver<Coming> {
        let mut coming = self.lock_coming_media();
        if let Some(on_its_way) = coming.get(&due.id) {
            return on_its_way.clone();
        }
        let (told, heard) = watch::channel(Coming::Asked);
        coming.insert(due.id.clone(), heard.clone());
        let (hub, due) = (self.clone(), due.clone());
        tokio::spawn(async move {
            let ended = match hub.receive_media(&due, urgent, &told).await {
                Ok(()) => Coming::Here,
                Err(why) => Coming::Failed(why),
            };
            hub.lock_coming_media().remove(&due.id);
            told.send_replace(ended);
        });
        heard
    }

    fn lock_coming_media(&self) -> MutexGuard<'_, ComingMedia> {
        self.coming_media.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    async fn receive_media(&self, due: &DueMedia, urgent: bool, told: &watch::Sender<Coming>) -> Result<(), NotCome> {
        if !self.media.has(&due.id) {
            let received = self.receive_from(due, urgent, told).await;
            if received == Err(NotCome::Gone) {
                self.forget_due(due, Some(&due.server))?;
            }
            received?;
        }
        self.forget_due(due, None)
    }

    fn forget_due(&self, due: &DueMedia, server: Option<&str>) -> Result<(), NotCome> {
        self.store.forget_due_media(&due.id, server).map_err(|error| {
            tracing::warn!("couldn't note that a moved thread's file came: {error:#}");
            NotCome::Later
        })
    }

    async fn receive_from(&self, due: &DueMedia, urgent: bool, told: &watch::Sender<Coming>) -> Result<(), NotCome> {
        let links = self.links().ok_or(NotCome::Unreached)?;
        if !links.access.links_to(&due.server, links.me()).await {
            return Err(NotCome::Unreached);
        }
        let request = LinkRequest::Media { id: due.id.clone(), urgent };
        let asked = async {
            let (send, mut recv) = links.open(&due.server, &request).await?;
            let reply = read_frame(&mut recv).await?.context("The other server hung up.")?;
            anyhow::Ok((send, recv, reply))
        };
        let answered = timeout(ANSWER_WITHIN, asked).await.context("The other server didn't answer in time.");
        let (mut send, mut recv, reply) = answered.flatten().map_err(|error| {
            tracing::debug!(id = due.id, server = due.server, "couldn't ask for a moved thread's file: {error:#}");
            NotCome::Unreached
        })?;
        let size = match reply {
            LinkReply::Media { size } if size <= MAX_SIZE => size,
            LinkReply::Retry { message } => {
                tracing::debug!(id = due.id, server = due.server, "a moved thread's file comes later: {message}");
                return Err(NotCome::Later);
            }
            other => {
                tracing::warn!(id = due.id, server = due.server, "a moved thread's file won't come: {other:?}");
                return Err(NotCome::Gone);
            }
        };
        self.receive_bytes(&due.id, size, &mut recv, told).await?;
        // Lost on the way, that server only keeps its copy for longer.
        if write_frame(&mut send, &true).await.is_ok() {
            let _ = send.finish();
        }
        Ok(())
    }

    async fn receive_bytes(
        &self,
        id: &str,
        size: u64,
        recv: &mut RecvStream,
        told: &watch::Sender<Coming>,
    ) -> Result<(), NotCome> {
        let unkept = |error: anyhow::Error| {
            tracing::warn!(id, "couldn't keep a moved thread's file: {error:#}");
            NotCome::Later
        };
        let mut incoming = self.media.receive(id).await.map_err(unkept)?;
        told.send_replace(Coming::Arriving { file: incoming.path().to_path_buf(), size, received: 0 });
        let mut buffer = vec![0; CHUNK];
        let mut left = size;
        while left > 0 {
            let wanted = buffer.len().min(left as usize);
            let read = timeout(STALLED_AFTER, recv.read(&mut buffer[..wanted])).await;
            let Ok(Ok(Some(read))) = read else { return Err(NotCome::Unreached) };
            incoming.write(&buffer[..read]).await.map_err(|error| unkept(error.into()))?;
            left -= read as u64;
            told.send_modify(|coming| {
                if let Coming::Arriving { received, .. } = coming {
                    *received = size - left;
                }
            });
        }
        if !incoming.keep().map_err(|error| unkept(error.into()))? {
            tracing::warn!(id, "a moved thread's file isn't what its name says");
            return Err(NotCome::Gone);
        }
        Ok(())
    }

    /// What `to` is told, which asks for a file of a thread that moved there.
    pub(super) fn offer_media(&self, to: &str, id: &str) -> anyhow::Result<LinkReply> {
        if !self.store.owes_media(to, id).context(TryAgain)? {
            bail!("No thread that moved there shows that file.");
        }
        if let Some(size) = self.media.size(id) {
            return Ok(LinkReply::Media { size });
        }
        if self.store.media_due(id).context(TryAgain)?.is_some() {
            return Ok(LinkReply::Retry { message: "That file is still on its way here.".to_string() });
        }
        bail!("This server no longer has that file.")
    }

    /// Sends `to` the file it was offered, which is kept for it no longer once it has it.
    pub async fn give_media(
        &self,
        to: &str,
        id: &str,
        urgent: bool,
        mut send: SendStream,
        mut recv: RecvStream,
    ) -> anyhow::Result<()> {
        if !urgent {
            send.set_priority(NOT_URGENT)?;
        }
        let (file, size) = self.media.open(id).await?;
        tokio::io::copy(&mut file.take(size), &mut send).await?;
        send.finish()?;
        if read_frame(&mut recv).await? == Some(true) {
            self.store.forget_owed_media(to, id)?;
        }
        Ok(())
    }
}

/// A file on its way here, to pass on while it comes.
pub struct Arriving {
    pub size: u64,
    file: tokio::fs::File,
    coming: watch::Receiver<Coming>,
}

impl Arriving {
    /// Follows the file from its start. `None` when it isn't on its way any more.
    async fn follow(coming: watch::Receiver<Coming>) -> Option<Self> {
        let Coming::Arriving { file, size, .. } = coming.borrow().clone() else { return None };
        // Kept meanwhile, it is no longer there.
        let file = tokio::fs::File::open(file).await.ok()?;
        Some(Self { size, file, coming })
    }

    /// Writes the file on as it comes. Its last byte waits until the whole file is known to be
    /// right, so that one that isn't is cut off.
    pub async fn pass_on(mut self, to: &mut (impl AsyncWrite + Unpin)) -> anyhow::Result<()> {
        let mut sent = 0;
        while sent < self.size {
            let ready = match &*self.coming.borrow_and_update() {
                Coming::Arriving { received, .. } => (*received).min(self.size - 1),
                Coming::Here => self.size,
                Coming::Asked | Coming::Failed(_) => bail!("The file was cut off on its way here."),
            };
            if ready == sent {
                self.coming.changed().await?;
                continue;
            }
            let passed = tokio::io::copy(&mut (&mut self.file).take(ready - sent), to).await?;
            if passed == 0 {
                bail!("The file is shorter than it was said to be.");
            }
            sent += passed;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn arriving(file: &std::path::Path, received: u64) -> Coming {
        Coming::Arriving { file: file.to_path_buf(), size: 6, received }
    }

    #[tokio::test]
    async fn a_file_is_passed_on_as_it_comes_and_ends_only_once_it_is_kept() {
        let folder = tempfile::tempdir().unwrap();
        let (part, kept) = (folder.path().join("shot.part"), folder.path().join("shot.png"));
        std::fs::write(&part, "abc").unwrap();
        let (told, heard) = watch::channel(arriving(&part, 3));
        let (mut out, mut read) = tokio::io::duplex(64);
        let arriving_file = Arriving::follow(heard).await.unwrap();
        let passing = tokio::spawn(async move { arriving_file.pass_on(&mut out).await });
        let mut start = [0; 3];
        read.read_exact(&mut start).await.unwrap();
        assert_eq!(&start, b"abc");

        std::fs::OpenOptions::new().append(true).open(&part).unwrap().write_all(b"def").unwrap();
        told.send_replace(arriving(&part, 6));
        let mut more = [0; 2];
        read.read_exact(&mut more).await.unwrap();
        assert_eq!(&more, b"de");
        assert!(timeout(Duration::from_millis(50), read.read_u8()).await.is_err(), "the last byte waits");

        std::fs::rename(&part, &kept).unwrap();
        told.send_replace(Coming::Here);
        assert_eq!(read.read_u8().await.unwrap(), b'f');
        passing.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn a_file_that_fails_on_its_way_is_cut_off() {
        let folder = tempfile::tempdir().unwrap();
        let part = folder.path().join("shot.part");
        std::fs::write(&part, "abcdef").unwrap();
        let (told, heard) = watch::channel(arriving(&part, 6));
        let arriving = Arriving::follow(heard).await.unwrap();
        told.send_replace(Coming::Failed(NotCome::Later));
        assert!(arriving.pass_on(&mut Vec::new()).await.is_err());
    }
}
