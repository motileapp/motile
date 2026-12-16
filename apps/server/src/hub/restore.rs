//! Taking over the bots of a server the account unlinked: their records, chats and memory from this
//! server's copy of its log, their home folders from the bucket. They keep their ids, start on new
//! sessions, and their routines stay paused until the user turns them on, but the built-in one.

use std::collections::{HashMap, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;

use anyhow::{Context, bail};
use motile_protocol::wire::{CopiedBot, CopiedChat, CopiedGroup, CopiedMemoryVersion, Item, Message, Routine};
use object_store::ObjectStore;
use rusqlite::Connection;

use super::{Hub, Live, Slot};
use crate::backup::homes;
use crate::bots::BotRecord;
use crate::groups::GroupRecord;
use crate::pages::{self, PageRecord};
use crate::routines::RoutineRecord;
use crate::store::{Store, StoredThread, TitleSource};
use crate::sync::Stamp;

/// One restore at a time, so that two never fetch into the same folders.
static RESTORING: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// What a restore keeps, read from the copy before anything is written, and how far the copy
/// went then.
struct Taken {
    chats: Vec<(StoredThread, Vec<Item>)>,
    bots: Vec<(CopiedBot, Vec<CopiedMemoryVersion>)>,
    groups: Vec<GroupRecord>,
    stamp: Option<Stamp>,
}

/// The copy took in a batch while the restore read it, which reads it again.
#[derive(Debug)]
struct CopyMoved;

impl std::fmt::Display for CopyMoved {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        f.write_str("This server's copy of that server changed while it was taken over. Try again.")
    }
}

impl std::error::Error for CopyMoved {}

/// The bots a restore took over and the media their chats show.
pub struct Restored {
    pub bot_ids: Vec<String>,
    pub media: Vec<String>,
}

impl Hub {
    /// Takes over the bots of `origin` among `bot_ids` this server's copy keeps, doesn't run already
    /// and the bucket has the home of, and the group chats all of whose members it then runs. All
    /// of it or nothing: the rows go in one transaction once the homes are in place.
    pub async fn restore_bots(
        self: &Arc<Self>,
        origin: &str,
        bot_ids: &[String],
        bucket: Arc<dyn ObjectStore>,
    ) -> anyhow::Result<Restored> {
        let _restoring = RESTORING.lock().await;
        let reread = Store::origin_stamp(&self.store.connection(), origin)?.and_then(|stamp| stamp.reread);
        let running: HashSet<String> = self.lock_bots().keys().cloned().collect();
        let kept: HashSet<String> = self.store.load_bots()?.into_iter().map(|bot| bot.id).collect();
        let wanted = |bot: &CopiedBot| bot_ids.contains(&bot.id) && !running.contains(&bot.id);
        let copied: Vec<CopiedBot> = self.store.copied_bots(origin)?.into_iter().filter(wanted).collect();
        if copied.is_empty() {
            bail!("This server keeps no bots of that server to take over.");
        }
        let mut bots = Vec::new();
        let mut unbacked = Vec::new();
        for bot in copied {
            if !is_uuid(&bot.id) || !is_uuid(&bot.chat_id) {
                bail!("This server's copy names a bot by an id it can't have.");
            }
            let home = self.bot_home(&bot.id);
            if home.exists() {
                if kept.contains(&bot.id) {
                    bail!("{} already has a home folder on this server.", bot.name);
                }
                let at = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default();
                let aside = self.bots_folder.join(format!("{}.set-aside-{}", bot.id, at.as_millis()));
                tracing::warn!(bot_id = bot.id, aside = %aside.display(), "setting aside a home with no bot here");
                tokio::fs::rename(&home, &aside).await?;
            }
            if self.store.copied_chat(origin, &bot.chat_id)?.is_none() {
                tracing::warn!(bot_id = bot.id, "left a bot whose chat the copy lacks with the copy");
                continue;
            }
            match homes::has_home(bucket.as_ref(), origin, &bot.id).await? {
                true => bots.push(bot),
                false => unbacked.push(bot.name),
            }
        }
        if bots.is_empty() && unbacked.is_empty() {
            bail!("This server's copy lacks those bots' chats yet. Try again in a minute.");
        }
        if bots.is_empty() {
            bail!("Your bucket has no backup of {}'s home folder yet.", unbacked.join(", "));
        }
        let parts: Vec<PathBuf> = bots.iter().map(|bot| self.bots_folder.join(format!("{}.part", bot.id))).collect();
        let fetched = async {
            for (bot, part) in bots.iter().zip(&parts) {
                let _ = tokio::fs::remove_dir_all(part).await;
                homes::download(bucket.as_ref(), origin, &bot.id, part)
                    .await
                    .with_context(|| format!("Couldn't fetch {}'s home folder.", bot.name))?;
            }
            anyhow::Ok(())
        };
        if let Err(error) = fetched.await {
            remove_all(&parts);
            return Err(error);
        }
        let access = self.links().map(|links| links.access.clone());
        if let Some(access) = access
            && !(access.checked().await && access.is_removed(origin).await)
        {
            remove_all(&parts);
            bail!("That server is no longer unlinked from your account, or your account couldn't be reached.");
        }
        let (hub, origin) = (self.clone(), origin.to_string());
        let kept = tokio::task::spawn_blocking(move || {
            let attempt =
                || hub.take(&origin, &bots, &parts, reread).and_then(|taken| hub.keep(&origin, taken, &parts));
            let mut kept = attempt();
            for _ in 0..2 {
                if !kept.as_ref().is_err_and(|error| error.is::<CopyMoved>()) {
                    break;
                }
                kept = attempt();
            }
            remove_all(&parts);
            kept
        })
        .await??;
        if let Err(error) = self.run_restored(&kept.0) {
            tracing::error!("couldn't run the bots taken over, which run once the server starts again: {error:#}");
        }
        Ok(kept.1)
    }

    /// Reads what the restore keeps of the bots and the group chats from the copy, each chat set
    /// in its new home and each page with its program in the home fetched into `parts`, as long as
    /// the copy is read again from where it was when the restore started, as the client saw it.
    fn take(&self, origin: &str, bots: &[CopiedBot], parts: &[PathBuf], reread: Option<u64>) -> anyhow::Result<Taken> {
        let stamp = Store::origin_stamp(&self.store.connection(), origin)?;
        let now = stamp.and_then(|stamp| stamp.reread);
        if now.is_some_and(|now| reread.is_none_or(|was| now < was)) {
            bail!(
                "This server's copy of that server took in what it has to read again meanwhile. Try again in a minute."
            );
        }
        let mut taken = Taken { chats: Vec::new(), bots: Vec::new(), groups: Vec::new(), stamp };
        let copied = self.store.copied_bots(origin)?;
        for (bot, part) in bots.iter().zip(parts) {
            let bot = copied.iter().find(|copied| copied.id == bot.id).ok_or(CopyMoved)?;
            let chat =
                self.store.copied_chat(origin, &bot.chat_id)?.context("This server's copy lacks a bot's chat.")?;
            taken.chats.push(self.chat_of(origin, chat, self.bot_home(&bot.id))?);
            let pages = bot.pages.iter().filter(|page| {
                pages::check_slug(&page.page.slug).is_ok() && pages::read_program(part, &page.page.slug).is_ok()
            });
            let bot = CopiedBot { pages: pages.cloned().collect(), ..bot.clone() };
            let memory = self.store.copied_memory(origin, &bot.id)?;
            bring_memory(part, &memory)?;
            taken.bots.push((bot, memory));
        }
        let mut here: HashSet<String> = self.store.load_bots()?.into_iter().map(|bot| bot.id).collect();
        here.extend(bots.iter().map(|bot| bot.id.clone()));
        let kept: HashSet<String> = self.lock_groups().keys().cloned().collect();
        for group in self.store.copied_groups(origin)? {
            let whole = group.members.iter().all(|bot_id| here.contains(bot_id));
            if !whole || kept.contains(&group.id) || !is_uuid(&group.id) || !is_uuid(&group.chat_id) {
                continue;
            }
            let Some(chat) = self.store.copied_chat(origin, &group.chat_id)? else { continue };
            let home = group.members.first().map(|bot_id| self.bot_home(bot_id)).unwrap_or_default();
            taken.chats.push(self.chat_of(origin, chat, home)?);
            taken.groups.push(group_record(group));
        }
        Ok(taken)
    }

    /// Puts the homes fetched into `parts` in place, then keeps what was taken and hands the
    /// copies over in one transaction, taking the homes back if it fails. Answers with the chats.
    fn keep(&self, origin: &str, taken: Taken, parts: &[PathBuf]) -> anyhow::Result<(Vec<String>, Restored)> {
        let homes = taken.bots.iter().map(|(bot, _)| self.bot_home(&bot.id)).zip(parts);
        let placed = place_homes(homes)?;
        let chats: Vec<String> = taken.chats.iter().map(|(stored, _)| stored.thread.id.clone()).collect();
        let bot_ids: Vec<String> = taken.bots.iter().map(|(bot, _)| bot.id.clone()).collect();
        let media: HashSet<String> =
            taken.chats.iter().flat_map(|(_, items)| items.iter().flat_map(shown_media)).collect();
        let written = (|| {
            let mut connection = self.store.connection();
            let transaction = connection.transaction()?;
            if Store::origin_stamp(&transaction, origin)? != taken.stamp {
                return Err(anyhow::Error::new(CopyMoved));
            }
            write_taken(&transaction, &taken)?;
            for (stored, items) in &taken.chats {
                for id in items.iter().flat_map(shown_media) {
                    transaction.execute(
                        "INSERT OR IGNORE INTO media (thread_id, id) VALUES (?1, ?2)",
                        [stored.thread.id.as_str(), id.as_str()],
                    )?;
                }
            }
            Store::write_hand_over(&transaction, origin, &chats, &bot_ids)?;
            anyhow::Ok(transaction.commit()?)
        })();
        if let Err(error) = written {
            for (home, part) in placed {
                let _ = std::fs::rename(home, part);
            }
            return Err(error);
        }
        Ok((chats, Restored { bot_ids, media: media.into_iter().collect() }))
    }

    /// The chat as this server's own: in `cwd`, on an account of its agent here, at rest.
    fn chat_of(&self, origin: &str, chat: CopiedChat, cwd: PathBuf) -> anyhow::Result<(StoredThread, Vec<Item>)> {
        let mut thread = chat.thread;
        let account = self
            .agent_accounts()
            .into_iter()
            .find(|account| account.id == thread.agent_account && account.agent == thread.agent);
        thread.agent_account = account.unwrap_or_else(|| self.default_account(thread.agent)).id;
        thread.cwd = cwd.to_string_lossy().into_owned();
        thread.running = false;
        thread.monitoring = false;
        thread.needs_approval = false;
        thread.asking = None;
        thread.interruption = None;
        thread.dialogs = Vec::new();
        thread.terminals = Vec::new();
        let items = self.store.copied_items(origin, &thread.id)?;
        let stored = StoredThread {
            thread,
            session_id: None,
            title_source: TitleSource::User,
            next_seq: items.iter().map(|item| item.seq + 1).max().unwrap_or(0),
            worktree: None,
            reports: false,
            started_by: None,
            started_on: None,
            bot_id: chat.bot_id,
            group_id: chat.group_id,
        };
        Ok((stored, items))
    }

    /// Runs the bots and group chats now kept, as if the server had started with them.
    fn run_restored(&self, chat_ids: &[String]) -> anyhow::Result<()> {
        let chats: Vec<StoredThread> =
            self.store.load_threads()?.into_iter().filter(|stored| chat_ids.contains(&stored.thread.id)).collect();
        let states = super::bots::load(&self.store, &chats, &self.bots_folder, self.bot_screens.own())?;
        let groups = super::groups::load(&self.store, &chats)?;
        for stored in chats {
            let live = Live::new(stored, self.media.clone(), self.readable.clone());
            self.lock_threads().insert(live.stored.thread.id.clone(), Slot::new(live));
        }
        let mut bots = Vec::new();
        {
            let mut kept = self.lock_bots();
            for state in states {
                bots.push(state.bot.clone());
                kept.insert(state.record.id.clone(), state);
            }
        }
        let group_ids: Vec<String> = groups.iter().map(|(record, _)| record.id.clone()).collect();
        self.restore_groups(groups);
        self.follow_memory_folders(&[]);
        for bot in bots {
            self.send_list(Message::BotUpsert { bot });
        }
        let groups: Vec<_> = {
            let kept = self.lock_groups();
            group_ids.iter().filter_map(|id| kept.get(id).map(|state| state.group.clone())).collect()
        };
        for group in groups {
            self.send_list(Message::GroupUpsert { group });
        }
        Ok(())
    }
}

/// Writes the chats with their items, the bots with their routines paused but the built-in one,
/// their pages and memory, and the group chats.
fn write_taken(connection: &Connection, taken: &Taken) -> rusqlite::Result<()> {
    for (stored, items) in &taken.chats {
        Store::write_thread(connection, stored)?;
        for item in items {
            Store::write_item(connection, &stored.thread.id, item)?;
        }
    }
    for (bot, memory) in &taken.bots {
        Store::write_bot(connection, &bot_record(bot))?;
        for routine in &bot.routines {
            let routine = Routine {
                enabled: routine.enabled && routine.built_in,
                failures: 0,
                next_run_at: None,
                checked: None,
                ..routine.clone()
            };
            Store::write_routine(
                connection,
                &RoutineRecord { bot_id: bot.id.clone(), routine, watched: None, due_at: None },
            )?;
        }
        for page in &bot.pages {
            Store::write_page(connection, &PageRecord { bot_id: bot.id.clone(), page: page.page.clone() })?;
            if !page.state.is_null() {
                Store::write_page_state(connection, &page.page.id, &page.state)?;
            }
        }
        Store::write_restored_memory(connection, &bot.id, memory)?;
    }
    for group in &taken.groups {
        Store::write_group(connection, group)?;
    }
    Ok(())
}

fn bot_record(bot: &CopiedBot) -> BotRecord {
    BotRecord {
        id: bot.id.clone(),
        chat_id: bot.chat_id.clone(),
        name: bot.name.clone(),
        description: bot.description.clone(),
        face: bot.face,
        time_zone: bot.time_zone.clone(),
        asleep_at: bot.asleep_at,
        woke_at: bot.woke_at,
        muted: bot.muted,
        created_at: bot.created_at,
        updated_at: bot.updated_at,
    }
}

/// Writes the newest version of each memory file into the fetched home where the home has an
/// older one or none, as the log can go further than the bucket's home. A file no version has is
/// an edit the bot's memory hasn't taken in yet, which stays.
fn bring_memory(home: &Path, memory: &[CopiedMemoryVersion]) -> anyhow::Result<()> {
    let mut by_path: HashMap<&str, Vec<&CopiedMemoryVersion>> = HashMap::new();
    for version in memory {
        by_path.entry(version.path.as_str()).or_default().push(version);
    }
    for (path, mut versions) in by_path {
        versions.sort_by_key(|version| version.id);
        let Some((newest, earlier)) = versions.split_last() else { continue };
        let relative = Path::new(path);
        let memory_file = path == "MEMORY.md" || path.starts_with("memory/");
        if !memory_file || !relative.components().all(|part| matches!(part, Component::Normal(_))) {
            continue;
        }
        let file = home.join(relative);
        let current = match std::fs::read(&file) {
            Ok(bytes) => match String::from_utf8(bytes) {
                Ok(text) => Some(text),
                Err(_) => continue,
            },
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
            Err(_) => continue,
        };
        let older = current.is_none() || earlier.iter().any(|version| version.text == current);
        if current == newest.text || !older {
            continue;
        }
        match &newest.text {
            Some(text) => {
                if let Some(folder) = file.parent() {
                    std::fs::create_dir_all(folder)?;
                }
                std::fs::write(&file, text)?;
            }
            None => std::fs::remove_file(&file)?,
        }
    }
    Ok(())
}

fn is_uuid(id: &str) -> bool {
    uuid::Uuid::parse_str(id).is_ok()
}

fn remove_all(folders: &[PathBuf]) {
    for folder in folders {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// Moves each fetched home in place, or none: a move that fails takes back the ones before it.
fn place_homes<'a>(homes: impl Iterator<Item = (PathBuf, &'a PathBuf)>) -> anyhow::Result<Vec<(PathBuf, &'a PathBuf)>> {
    let mut placed = Vec::new();
    for (home, part) in homes {
        if let Err(error) = std::fs::rename(part, &home) {
            for (home, part) in placed {
                let _ = std::fs::rename(home, part);
            }
            return Err(error.into());
        }
        placed.push((home, part));
    }
    Ok(placed)
}

fn group_record(group: CopiedGroup) -> GroupRecord {
    GroupRecord {
        id: group.id,
        chat_id: group.chat_id,
        title: group.title,
        members: group.members,
        asleep_at: group.asleep_at,
        woke_at: group.woke_at,
        muted: group.muted,
        created_at: group.created_at,
        updated_at: group.updated_at,
    }
}

/// The ids of the images and videos an item shows, and of their posters.
fn shown_media(item: &Item) -> Vec<String> {
    let value = serde_json::to_value(item).unwrap_or_default();
    let Some(media) = value.get("media").and_then(|media| media.as_array()) else { return Vec::new() };
    let ids = media.iter().flat_map(|media| [media.get("id"), media.get("poster")]);
    ids.flatten().filter_map(|id| id.as_str().map(String::from)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn version(id: i64, path: &str, text: Option<&str>) -> CopiedMemoryVersion {
        CopiedMemoryVersion {
            id,
            bot_id: "scout".to_string(),
            path: path.to_string(),
            text: text.map(String::from),
            added: 0,
            removed: 0,
            by: "agent".to_string(),
            saved_at: 0.0,
            restored_from: None,
        }
    }

    #[test]
    fn a_home_behind_its_memory_takes_the_newest_version_and_an_edit_it_never_saw_stays() {
        let home = tempfile::tempdir().unwrap();
        std::fs::create_dir_all(home.path().join("memory")).unwrap();
        std::fs::write(home.path().join("MEMORY.md"), "- Old").unwrap();
        std::fs::write(home.path().join("memory/deploys.md"), "- Edited by hand").unwrap();
        let memory = [
            version(1, "MEMORY.md", Some("- Old")),
            version(2, "MEMORY.md", Some("- New")),
            version(3, "memory/deploys.md", Some("- Fridays")),
            version(4, "memory/deploys.md", Some("- Mondays")),
            version(5, "memory/people.md", Some("- Alex")),
        ];

        bring_memory(home.path(), &memory).unwrap();

        let read = |path: &str| std::fs::read_to_string(home.path().join(path)).unwrap();
        assert_eq!(read("MEMORY.md"), "- New");
        assert_eq!(read("memory/deploys.md"), "- Edited by hand");
        assert_eq!(read("memory/people.md"), "- Alex");
    }
}
