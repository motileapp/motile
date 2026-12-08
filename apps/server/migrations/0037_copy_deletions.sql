-- The removed servers' threads the user deleted from this server's copies, by the removed server's
-- key. They go into the change log, so every other server drops them from its copy too.
CREATE TABLE copy_deletions (
    server TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    change INTEGER NOT NULL DEFAULT 0,
    PRIMARY KEY (server, thread_id)
);
CREATE INDEX copy_deletions_by_change ON copy_deletions(change);

CREATE TRIGGER copy_deletions_inserted AFTER INSERT ON copy_deletions BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE copy_deletions SET change = (SELECT change FROM sync) WHERE rowid = NEW.rowid;
END;

-- The deletions in the copies of the other servers' logs, `origin` being the log's.
CREATE TABLE copied_copy_deletions (
    origin TEXT NOT NULL,
    server TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    change INTEGER NOT NULL,
    PRIMARY KEY (origin, server, thread_id)
);
CREATE INDEX copied_copy_deletions_by_change ON copied_copy_deletions(origin, change);
CREATE INDEX copied_copy_deletions_by_thread ON copied_copy_deletions(server, thread_id);
