//! Group chats: the user and two or more of the server's bots in one chat. The chat runs on the
//! threads' runtime as a row of `threads` that names its group, and is never listed as a thread.
//! Each member answers in a turn of its own, in a session of its own.

use rusqlite::params;

use crate::store::Store;

/// How many times one member may hand over to another by @mentioning it, for one message of the
/// user's.
pub const MAX_HAND_OVERS: u32 = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct GroupRecord {
    pub id: String,
    pub chat_id: String,
    /// Empty while it is called by its members' names.
    pub title: String,
    /// Its bots, in the order they answer.
    pub members: Vec<String>,
    pub asleep_at: Option<f64>,
    /// When it last woke, which brings it to the top of the list.
    pub woke_at: Option<f64>,
    pub muted: bool,
    pub created_at: f64,
    pub updated_at: f64,
}

/// A member of a group chat as the others are told of it.
pub struct Seat<'a> {
    pub name: &'a str,
    pub description: &'a str,
}

/// What a member's agent is told of the group chat it answers in, after its own instructions.
pub fn note(title: &str, name: &str, others: &[Seat]) -> String {
    let named: Vec<String> = others
        .iter()
        .map(|seat| match seat.description.is_empty() {
            true => seat.name.to_string(),
            false => format!("{} ({})", seat.name, seat.description),
        })
        .collect();
    let example = others.first().map_or(name, |seat| seat.name);
    format!(
        "\n\nYou are {name} in the group chat \"{title}\" with the user and {}. The others are bots like you, each \
         with its instructions and its own home folder. Your turn comes when the user writes, or when another \
         member @mentions you; you are given what was said since your last turn. Answer only when you have \
         something to add: when you don't, call the motile tool nothing_new and end your turn with one short line, \
         which the chat leaves out. Keep to your part, and don't repeat what the others said. To hand over to \
         another member, @mention it by its name, as @{example}, and it answers after you. Your routines and pages \
         stay your own.",
        named.join(", "),
    )
}

/// What a member is told as its turn starts: who it answers, and what they said.
pub fn turn_prompt(name: &str, from: &str, text: &str) -> String {
    format!(
        "It is your turn in the group chat, {name}. {from} wrote:\n\n{text}\n\nAnswer the group if you have \
         something to add; otherwise call nothing_new."
    )
}

impl Store {
    pub fn load_groups(&self) -> rusqlite::Result<Vec<GroupRecord>> {
        let connection = self.connection();
        let mut statement = connection
            .prepare("SELECT id, chat_id, title, asleep_at, woke_at, muted, created_at, updated_at FROM group_chats")?;
        let groups = statement.query_map([], |row| {
            Ok(GroupRecord {
                id: row.get(0)?,
                chat_id: row.get(1)?,
                title: row.get(2)?,
                members: Vec::new(),
                asleep_at: row.get(3)?,
                woke_at: row.get(4)?,
                muted: row.get(5)?,
                created_at: row.get(6)?,
                updated_at: row.get(7)?,
            })
        })?;
        let mut groups = groups.collect::<rusqlite::Result<Vec<_>>>()?;
        let mut statement = connection.prepare("SELECT group_id, bot_id FROM group_members ORDER BY seat")?;
        let seats = statement.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
        for seat in seats {
            let (group_id, bot_id) = seat?;
            if let Some(group) = groups.iter_mut().find(|group| group.id == group_id) {
                group.members.push(bot_id);
            }
        }
        Ok(groups)
    }

    pub fn save_group(&self, group: &GroupRecord) -> rusqlite::Result<()> {
        let mut connection = self.connection();
        let transaction = connection.transaction()?;
        transaction.execute(
            "INSERT OR REPLACE INTO group_chats (id, chat_id, title, asleep_at, woke_at, muted, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                group.id,
                group.chat_id,
                group.title,
                group.asleep_at,
                group.woke_at,
                group.muted,
                group.created_at,
                group.updated_at,
            ],
        )?;
        transaction.execute("DELETE FROM group_members WHERE group_id = ?1", [&group.id])?;
        for (seat, bot_id) in group.members.iter().enumerate() {
            transaction.execute(
                "INSERT INTO group_members (group_id, bot_id, seat) VALUES (?1, ?2, ?3)",
                params![group.id, bot_id, seat as i64],
            )?;
        }
        transaction.commit()
    }

    pub fn delete_group(&self, group_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM group_chats WHERE id = ?1", [group_id])?;
        Ok(())
    }

    /// What the group chat's members last said that wasn't left out: its text and time, and which
    /// member said it.
    pub fn latest_member_reply(&self, chat_id: &str) -> rusqlite::Result<Option<(String, f64, String, String)>> {
        let connection = self.reader();
        let mut statement = connection.prepare(
            "SELECT json_extract(payload, '$.type'), COALESCE(json_extract(payload, '$.text'), ''),
                    json_extract(payload, '$.created_at'), json_extract(payload, '$.actor.bot_id'),
                    json_extract(payload, '$.actor.name'), json_extract(payload, '$.quiet')
             FROM items
             WHERE thread_id = ?1 AND json_extract(payload, '$.parent') IS NULL
                 AND json_extract(payload, '$.type') IN ('assistant', 'member_turn')
             ORDER BY seq DESC LIMIT 500",
        )?;
        let rows = statement.query_map([chat_id], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, f64>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, Option<String>>(4)?,
                row.get::<_, Option<bool>>(5)?,
            ))
        })?;
        let mut latest = None;
        for row in rows {
            let (kind, text, at, bot_id, name, quiet) = row?;
            match (kind.as_str(), bot_id, name) {
                ("member_turn", ..) if quiet == Some(true) => latest = None,
                ("member_turn", ..) if latest.is_some() => break,
                ("assistant", Some(bot_id), Some(name)) if latest.is_none() && !text.is_empty() => {
                    latest = Some((text, at, bot_id, name));
                }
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
    fn a_member_is_told_who_else_is_in_the_group_and_how_to_hand_over() {
        let others =
            [Seat { name: "Ledger", description: "Keeps the invoices" }, Seat { name: "Nap", description: "" }];
        let note = note("Ops", "Scout", &others);
        assert!(
            note.contains(
                "You are Scout in the group chat \"Ops\" with the user and Ledger (Keeps the invoices), Nap."
            )
        );
        assert!(note.contains("as @Ledger,"));
        assert!(note.contains("nothing_new"));
        assert_eq!(
            turn_prompt("Scout", "The user", "How are the deploys?"),
            "It is your turn in the group chat, Scout. The user wrote:\n\nHow are the deploys?\n\nAnswer the group \
             if you have something to add; otherwise call nothing_new."
        );
    }
}
