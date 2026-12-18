//! Bots: long-lived agents with a home folder, a memory and one endless chat. The chat runs on the
//! threads' runtime as a row of `threads` that names its bot, and is never listed as a thread.

use std::path::{Path, PathBuf};

use motile_protocol::wire::{BotColor, BotFace, BotFile, BotShape};
use rusqlite::{Connection, params};

use crate::store::{Store, as_text, from_text};

/// How much of the session's context a turn may leave used before the bot saves its memory and
/// goes on in a new session.
pub const ROTATE_AT: f64 = 0.8;
/// How much of the bot's latest reply the sidebar is sent.
const LATEST_CHARS: usize = 160;
const MAX_FILE_CHARS: usize = 200_000;

/// What the clients are told the bot is, but what its chat says of it.
#[derive(Clone, Debug, PartialEq)]
pub struct BotRecord {
    pub id: String,
    pub chat_id: String,
    pub name: String,
    pub description: String,
    pub face: BotFace,
    pub time_zone: String,
    pub asleep_at: Option<f64>,
    /// When it last woke, which brings it to the top of the list.
    pub woke_at: Option<f64>,
    pub muted: bool,
    pub created_at: f64,
    pub updated_at: f64,
}

/// What a bot's agent is told of who it is.
#[derive(Clone, Debug, PartialEq)]
pub struct BotBrief {
    pub name: String,
    pub server: String,
    pub home: String,
    /// What it is told of the group chat it answers in, when it does.
    pub group: Option<String>,
}

pub fn home(bots_folder: &Path, bot_id: &str) -> PathBuf {
    bots_folder.join(bot_id)
}

/// Makes the bot's home folder with its starter instructions and an empty memory, keeping what is
/// there already.
pub fn make_home(home: &Path, name: &str) -> std::io::Result<()> {
    std::fs::create_dir_all(home)?;
    let instructions = home.join(BotFile::Instructions.name());
    if !instructions.exists() {
        std::fs::write(instructions, starter_instructions(name))?;
    }
    let memory = home.join(BotFile::Memory.name());
    if !memory.exists() {
        std::fs::write(memory, "")?;
    }
    Ok(())
}

pub fn starter_instructions(name: &str) -> String {
    format!("You are {name}. The user hasn't told you what you are for yet.\n")
}

pub fn read_file(home: &Path, file: BotFile) -> anyhow::Result<String> {
    match std::fs::read_to_string(home.join(file.name())) {
        Ok(text) => Ok(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        Err(error) => Err(error.into()),
    }
}

pub fn write_file(home: &Path, file: BotFile, text: &str) -> anyhow::Result<()> {
    if text.chars().count() > MAX_FILE_CHARS {
        anyhow::bail!("That is too long for {}.", file.name());
    }
    std::fs::create_dir_all(home)?;
    std::fs::write(home.join(file.name()), text)?;
    Ok(())
}

/// The prompt of the bot's first turn, which the chat doesn't show.
pub fn greeting_prompt(name: &str) -> String {
    format!(
        "You were just created. Greet the user in one or two sentences as {name}, and ask what you should do for them."
    )
}

/// The prompt of the hidden turn before the bot's session is replaced by a new one.
pub const SAVE_MEMORY_PROMPT: &str = "Your context is nearly full, and your next turn starts a new session that \
     remembers only what your memory says. Save what matters now: durable facts, what the user wants, and where your \
     work stands, as dated lines in MEMORY.md, the newest first, with longer notes in memory/<topic>.md. Keep \
     MEMORY.md short. Reply with one short line once it is saved.";

/// What a bot's agent is told in place of what a thread's agent is.
pub fn instructions(brief: &BotBrief) -> String {
    let BotBrief { name, server, home, group } = brief;
    format!(
        "\n\nYou are {name}, a bot on the user's server {server}. Your home folder is {home}. You keep your \
         instructions in AGENTS.md there: rewrite it when the user tells you what you are for or how to work. \
         MEMORY.md there is your memory: read AGENTS.md and MEMORY.md at the start of every session, and write \
         durable facts to MEMORY.md as you learn them. Keep it short: one line per fact, starting with the date you \
         learned it (YYYY-MM-DD), the newest first. Longer notes go in memory/<topic>.md, each named by a line of \
         MEMORY.md; read one when you need it. The server writes memory/journal/YYYY-MM.md: a line each time an \
         agent you started finishes, fails or is stopped, so that past work is found there once it has left \
         MEMORY.md. Never keep secrets in your memory. The server keeps every version of it, which the user can \
         restore. Your chat with the user is endless. Set your \
         one-line description with the motile tool update_bot once you know what you are for. Routines are what \
         you do by yourself: on a schedule, or when what a command or a page returns changes. Make and change them with the motile tools create_routine, \
         update_routine, delete_routine and list_routines when the user asks for something to be done regularly. \
         A routine's times are the user's own, in their time zone, when you leave its time_zone out: set it only \
         for a time given in another zone, such as a reset at 12:00 UTC. \
         A prompt that starts \"The routine\" is one running: do what it says, and when you find nothing worth \
         telling the user, call the motile tool nothing_new and end with one short line, so that the run stays \
         quiet. Pages are what the user comes back to look at: dashboards and reports you build as openui-lang \
         programs and keep current, often from a routine's run. Save one with the motile tool save_page, and \
         change them with read_page, list_pages and delete_page. You work by yourself: do the work, then tell \
         the user what came of it.{}",
        group.as_deref().unwrap_or_default()
    )
}

/// The start of a reply, as the sidebar shows it.
pub fn latest_text(text: &str) -> String {
    let line = text.split_whitespace().collect::<Vec<_>>().join(" ");
    match line.char_indices().nth(LATEST_CHARS) {
        Some((at, _)) => format!("{}…", line[..at].trim_end()),
        None => line,
    }
}

/// The bots `filter` picks, each with the change that last logged it.
pub(crate) fn bots_where<P: rusqlite::Params>(
    connection: &Connection,
    filter: &str,
    tail: &str,
    parameters: P,
) -> rusqlite::Result<Vec<(BotRecord, u64)>> {
    let filter = if filter.is_empty() { String::new() } else { format!("WHERE {filter}") };
    let mut statement = connection.prepare(&format!(
        "SELECT id, chat_id, name, description, shape, color, time_zone, asleep_at, muted, created_at, updated_at,
                woke_at, change
         FROM bots {filter} {tail}"
    ))?;
    let bots = statement.query_map(parameters, |row| {
        let bot = BotRecord {
            id: row.get(0)?,
            chat_id: row.get(1)?,
            name: row.get(2)?,
            description: row.get(3)?,
            face: BotFace {
                shape: from_text::<BotShape>(&row.get::<_, String>(4)?).unwrap_or_default(),
                color: from_text::<BotColor>(&row.get::<_, String>(5)?).unwrap_or_default(),
            },
            time_zone: row.get(6)?,
            asleep_at: row.get(7)?,
            muted: row.get(8)?,
            created_at: row.get(9)?,
            updated_at: row.get(10)?,
            woke_at: row.get(11)?,
        };
        Ok((bot, row.get::<_, i64>(12)?.max(0) as u64))
    })?;
    bots.collect()
}

impl Store {
    pub fn load_bots(&self) -> rusqlite::Result<Vec<BotRecord>> {
        let bots = bots_where(&self.connection(), "", "", [])?;
        Ok(bots.into_iter().map(|(bot, _)| bot).collect())
    }

    pub fn save_bot(&self, bot: &BotRecord) -> rusqlite::Result<()> {
        Self::write_bot(&self.connection(), bot)
    }

    pub(crate) fn write_bot(connection: &Connection, bot: &BotRecord) -> rusqlite::Result<()> {
        connection.execute(
            "INSERT INTO bots (id, chat_id, name, description, shape, color, time_zone, asleep_at, muted, created_at,
                               updated_at, woke_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)
             ON CONFLICT (id) DO UPDATE SET chat_id = ?2, name = ?3, description = ?4, shape = ?5, color = ?6,
                 time_zone = ?7, asleep_at = ?8, muted = ?9, created_at = ?10, updated_at = ?11, woke_at = ?12",
            params![
                bot.id,
                bot.chat_id,
                bot.name,
                bot.description,
                as_text(&bot.face.shape),
                as_text(&bot.face.color),
                bot.time_zone,
                bot.asleep_at,
                bot.muted,
                bot.created_at,
                bot.updated_at,
                bot.woke_at,
            ],
        )?;
        Ok(())
    }

    pub fn delete_bot(&self, bot_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM bots WHERE id = ?1", [bot_id])?;
        Ok(())
    }

    /// The text and time of the chat's latest reply, but for what quiet runs of its routines said.
    pub fn latest_reply(&self, chat_id: &str) -> rusqlite::Result<Option<(String, f64)>> {
        let connection = self.reader();
        let mut statement = connection.prepare(
            "SELECT json_extract(payload, '$.type'), COALESCE(json_extract(payload, '$.text'), ''),
                    json_extract(payload, '$.created_at'), json_extract(payload, '$.outcome')
             FROM items
             WHERE thread_id = ?1 AND json_extract(payload, '$.parent') IS NULL
                 AND json_extract(payload, '$.type') IN ('assistant', 'user', 'routine_run')
             ORDER BY seq DESC LIMIT 500",
        )?;
        let rows = statement.query_map([chat_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f64>(2)?,
                row.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut latest = None;
        for row in rows {
            let (kind, text, at, outcome) = row?;
            match kind.as_str() {
                "assistant" if latest.is_none() && !text.is_empty() => latest = Some((text, at)),
                "routine_run" if outcome.as_deref() == Some("nothing_new") => latest = None,
                "assistant" => {}
                _ if latest.is_some() => break,
                _ => {}
            }
        }
        Ok(latest)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_home_has_the_starter_instructions_and_an_empty_memory_and_keeps_what_is_there() {
        let folder = tempfile::tempdir().unwrap();
        let home = home(folder.path(), "b1");
        make_home(&home, "Juniper").unwrap();
        assert_eq!(
            read_file(&home, BotFile::Instructions).unwrap(),
            "You are Juniper. The user hasn't told you what you are for yet.\n"
        );
        assert_eq!(read_file(&home, BotFile::Memory).unwrap(), "");

        write_file(&home, BotFile::Memory, "The user lives in Lisbon.\n").unwrap();
        make_home(&home, "Juniper").unwrap();
        assert_eq!(read_file(&home, BotFile::Memory).unwrap(), "The user lives in Lisbon.\n");
    }

    #[test]
    fn the_latest_text_is_one_line_cut_short() {
        assert_eq!(latest_text("Hello\n\nthere  you"), "Hello there you");
        let long = "word ".repeat(100);
        let cut = latest_text(&long);
        assert!(cut.ends_with('…') && cut.chars().count() <= LATEST_CHARS + 1);
    }
}
