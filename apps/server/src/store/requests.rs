//! The requests sent once, by their senders' ids, and the processes the server started.

use rusqlite::{OptionalExtension, params};

use super::Store;

/// How long a reply is kept for its sender to ask again, unless it says it has it.
pub const REPLY_KEPT_SECS: f64 = 7.0 * 24.0 * 3600.0;
/// How long an id is known at all. Longer than a sender sends one again.
pub const ID_KEPT_SECS: f64 = 14.0 * 24.0 * 3600.0;

/// A process the server started: the marker it carries, its thread, and its process group once it
/// started.
#[derive(Debug, Clone, PartialEq)]
pub struct RecordedRun {
    pub id: String,
    pub thread_id: Option<String>,
    pub process_group: Option<i32>,
}

/// What is known of a request by its id.
#[derive(Debug, PartialEq)]
pub enum Reserved {
    /// It is new, and now taken: run it.
    New,
    /// It ran, and this was its reply, or nothing when the reply is no longer kept.
    Done(Option<String>),
    /// It runs now, or ran in a server that stopped before it ended.
    Running,
}

impl Store {
    /// Takes `id` of `sender` for a request about to run, or says what became of it.
    pub fn reserve_request(&self, sender: &str, id: &str, now: f64) -> rusqlite::Result<Reserved> {
        let connection = self.connection();
        let inserted = connection.execute(
            "INSERT INTO requests (sender, id, at) VALUES (?1, ?2, ?3) ON CONFLICT DO NOTHING",
            params![sender, id, now],
        )?;
        if inserted == 1 {
            return Ok(Reserved::New);
        }
        let (done, reply): (bool, Option<String>) = connection.query_row(
            "SELECT done, reply FROM requests WHERE sender = ?1 AND id = ?2",
            params![sender, id],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(if done { Reserved::Done(reply) } else { Reserved::Running })
    }

    /// Keeps the reply of the request that ran.
    pub fn finish_request(&self, sender: &str, id: &str, reply: &str) -> rusqlite::Result<()> {
        self.connection().execute(
            "UPDATE requests SET done = 1, reply = ?3 WHERE sender = ?1 AND id = ?2",
            params![sender, id, reply],
        )?;
        Ok(())
    }

    /// Lets go of a request that was taken but didn't run, so that it runs when sent again.
    pub fn release_request(&self, sender: &str, id: &str) -> rusqlite::Result<()> {
        self.connection()
            .execute("DELETE FROM requests WHERE sender = ?1 AND id = ?2 AND done = 0", params![sender, id])?;
        Ok(())
    }

    /// Drops the replies the sender has.
    pub fn acknowledge_requests(&self, sender: &str, ids: &[String]) -> rusqlite::Result<()> {
        let connection = self.connection();
        let mut statement =
            connection.prepare_cached("UPDATE requests SET reply = NULL WHERE sender = ?1 AND id = ?2")?;
        for id in ids {
            statement.execute(params![sender, id])?;
        }
        Ok(())
    }

    /// Drops the replies a week old and the ids two weeks old. Requests a stopped server was
    /// running are done, with no reply to give.
    pub fn prune_requests(&self, now: f64, starting: bool) -> rusqlite::Result<()> {
        let connection = self.connection();
        connection.execute("UPDATE requests SET reply = NULL WHERE at < ?1", [now - REPLY_KEPT_SECS])?;
        connection.execute("DELETE FROM requests WHERE at < ?1", [now - ID_KEPT_SECS])?;
        if starting {
            connection.execute("UPDATE requests SET done = 1 WHERE done = 0", [])?;
        }
        Ok(())
    }

    /// Keeps the marker of a process about to start.
    pub fn record_run(&self, run_id: &str, thread_id: Option<&str>, now: f64) -> rusqlite::Result<()> {
        self.connection().execute(
            "INSERT OR REPLACE INTO runs (id, thread_id, at) VALUES (?1, ?2, ?3)",
            params![run_id, thread_id, now],
        )?;
        Ok(())
    }

    /// Keeps the process group of a process that started.
    pub fn record_run_group(&self, run_id: &str, process_group: i32) -> rusqlite::Result<()> {
        self.connection()
            .execute("UPDATE runs SET process_group = ?2 WHERE id = ?1", params![run_id, process_group])?;
        Ok(())
    }

    /// Forgets a process that ended.
    pub fn forget_run(&self, run_id: &str) -> rusqlite::Result<()> {
        self.connection().execute("DELETE FROM runs WHERE id = ?1", [run_id])?;
        Ok(())
    }

    /// The processes started and not known to have ended.
    pub fn runs(&self) -> rusqlite::Result<Vec<RecordedRun>> {
        let connection = self.connection();
        let mut statement = connection.prepare("SELECT id, thread_id, process_group FROM runs")?;
        let rows = statement.query_map([], |row| {
            Ok(RecordedRun { id: row.get(0)?, thread_id: row.get(1)?, process_group: row.get(2)? })
        })?;
        rows.collect()
    }

    pub fn run_of(&self, run_id: &str) -> rusqlite::Result<Option<Option<i32>>> {
        self.connection()
            .query_row("SELECT process_group FROM runs WHERE id = ?1", [run_id], |row| row.get(0))
            .optional()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store() -> Store {
        Store::open(std::path::Path::new(":memory:")).unwrap()
    }

    #[test]
    fn a_request_sent_again_gets_its_reply_and_never_runs_twice() {
        let store = store();

        assert_eq!(store.reserve_request("device", "a", 100.0).unwrap(), Reserved::New);
        assert_eq!(store.reserve_request("device", "a", 101.0).unwrap(), Reserved::Running);
        store.finish_request("device", "a", "{\"type\":\"ok\"}").unwrap();
        assert_eq!(
            store.reserve_request("device", "a", 102.0).unwrap(),
            Reserved::Done(Some("{\"type\":\"ok\"}".into()))
        );
        assert_eq!(store.reserve_request("other", "a", 102.0).unwrap(), Reserved::New, "ids are each sender's own");
    }

    #[test]
    fn a_reply_goes_once_acknowledged_or_old_and_the_id_two_weeks_on() {
        let store = store();
        for id in ["acked", "old", "older"] {
            store.reserve_request("device", id, 0.0).unwrap();
            store.finish_request("device", id, "reply").unwrap();
        }
        store.reserve_request("device", "recent", REPLY_KEPT_SECS).unwrap();
        store.finish_request("device", "recent", "reply").unwrap();

        store.acknowledge_requests("device", &["acked".into()]).unwrap();
        store.prune_requests(REPLY_KEPT_SECS + 1.0, false).unwrap();

        assert_eq!(store.reserve_request("device", "acked", 1.0).unwrap(), Reserved::Done(None));
        assert_eq!(store.reserve_request("device", "old", 1.0).unwrap(), Reserved::Done(None));
        assert_eq!(store.reserve_request("device", "recent", 1.0).unwrap(), Reserved::Done(Some("reply".into())));
        store.prune_requests(ID_KEPT_SECS + 1.0, false).unwrap();
        assert_eq!(store.reserve_request("device", "older", 1.0).unwrap(), Reserved::New);
    }

    #[test]
    fn a_request_a_stopped_server_ran_is_done_with_no_reply() {
        let store = store();
        store.reserve_request("device", "cut", 10.0).unwrap();

        store.prune_requests(11.0, true).unwrap();

        assert_eq!(store.reserve_request("device", "cut", 12.0).unwrap(), Reserved::Done(None));
    }
}
