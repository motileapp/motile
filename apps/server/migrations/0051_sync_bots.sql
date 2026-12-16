-- Bots, group chats, their chats and the bots' memory join the change log, so that the backup and
-- the other servers' copies keep them. A routine, a page or a seat logs its bot or group chat again.

ALTER TABLE bots ADD COLUMN change INTEGER NOT NULL DEFAULT 0;
ALTER TABLE group_chats ADD COLUMN change INTEGER NOT NULL DEFAULT 0;
ALTER TABLE bot_memory_versions ADD COLUMN change INTEGER NOT NULL DEFAULT 0;
CREATE INDEX bots_by_change ON bots(change);
CREATE INDEX group_chats_by_change ON group_chats(change);
CREATE INDEX bot_memory_versions_by_change ON bot_memory_versions(change);

CREATE TRIGGER bots_inserted AFTER INSERT ON bots BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE bots SET change = (SELECT change FROM sync) WHERE rowid = NEW.rowid;
END;
CREATE TRIGGER bots_updated AFTER UPDATE ON bots WHEN NEW.change = OLD.change BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE bots SET change = (SELECT change FROM sync) WHERE rowid = NEW.rowid;
END;
CREATE TRIGGER bots_deleted AFTER DELETE ON bots BEGIN
    UPDATE sync SET change = change + 1;
    INSERT OR REPLACE INTO tombstones (kind, id, change) VALUES ('bot', OLD.id, (SELECT change FROM sync));
END;

CREATE TRIGGER group_chats_inserted AFTER INSERT ON group_chats BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE group_chats SET change = (SELECT change FROM sync) WHERE rowid = NEW.rowid;
END;
CREATE TRIGGER group_chats_updated AFTER UPDATE ON group_chats WHEN NEW.change = OLD.change BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE group_chats SET change = (SELECT change FROM sync) WHERE rowid = NEW.rowid;
END;
CREATE TRIGGER group_chats_deleted AFTER DELETE ON group_chats BEGIN
    UPDATE sync SET change = change + 1;
    INSERT OR REPLACE INTO tombstones (kind, id, change) VALUES ('group', OLD.id, (SELECT change FROM sync));
END;

CREATE TRIGGER group_members_inserted AFTER INSERT ON group_members BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE group_chats SET change = (SELECT change FROM sync) WHERE id = NEW.group_id;
END;
CREATE TRIGGER group_members_deleted AFTER DELETE ON group_members BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE group_chats SET change = (SELECT change FROM sync) WHERE id = OLD.group_id;
END;

CREATE TRIGGER routines_inserted AFTER INSERT ON routines BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE bots SET change = (SELECT change FROM sync) WHERE id = NEW.bot_id;
END;
-- Only what the copy keeps: when it runs next and what a watch last saw change on every check.
CREATE TRIGGER routines_updated AFTER UPDATE ON routines
WHEN NEW.name IS NOT OLD.name OR NEW.prompt IS NOT OLD.prompt OR NEW.trigger IS NOT OLD.trigger
    OR NEW.enabled IS NOT OLD.enabled OR NEW.time_zone IS NOT OLD.time_zone OR NEW.missed IS NOT OLD.missed
    OR NEW.failures IS NOT OLD.failures OR NEW.last_run IS NOT OLD.last_run OR NEW.built_in IS NOT OLD.built_in
BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE bots SET change = (SELECT change FROM sync) WHERE id = NEW.bot_id;
END;
CREATE TRIGGER routines_deleted AFTER DELETE ON routines BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE bots SET change = (SELECT change FROM sync) WHERE id = OLD.bot_id;
END;

CREATE TRIGGER pages_inserted AFTER INSERT ON pages BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE bots SET change = (SELECT change FROM sync) WHERE id = NEW.bot_id;
END;
CREATE TRIGGER pages_updated AFTER UPDATE ON pages BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE bots SET change = (SELECT change FROM sync) WHERE id = NEW.bot_id;
END;
CREATE TRIGGER pages_deleted AFTER DELETE ON pages BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE bots SET change = (SELECT change FROM sync) WHERE id = OLD.bot_id;
END;

-- A version is never changed; pruning old ones logs nothing, as each copy prunes its own.
CREATE TRIGGER bot_memory_versions_inserted AFTER INSERT ON bot_memory_versions BEGIN
    UPDATE sync SET change = change + 1;
    UPDATE bot_memory_versions SET change = (SELECT change FROM sync) WHERE rowid = NEW.rowid;
END;

-- What the log passed over before goes in it now.
UPDATE bots SET change = change;
UPDATE group_chats SET change = change;
UPDATE bot_memory_versions SET change = (SELECT change FROM sync) + id;
UPDATE sync SET change = change + COALESCE((SELECT MAX(id) FROM bot_memory_versions), 0);
UPDATE threads SET change = change WHERE bot_id IS NOT NULL OR group_id IS NOT NULL;
UPDATE items SET change = change
WHERE thread_id IN (SELECT id FROM threads WHERE bot_id IS NOT NULL OR group_id IS NOT NULL);

CREATE TABLE copied_bots (
    origin TEXT NOT NULL,
    id TEXT NOT NULL,
    change INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (origin, id)
);
CREATE INDEX copied_bots_by_change ON copied_bots(origin, change);

CREATE TABLE copied_groups (
    origin TEXT NOT NULL,
    id TEXT NOT NULL,
    change INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (origin, id)
);
CREATE INDEX copied_groups_by_change ON copied_groups(origin, change);

CREATE TABLE copied_chats (
    origin TEXT NOT NULL,
    id TEXT NOT NULL,
    change INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (origin, id)
);
CREATE INDEX copied_chats_by_change ON copied_chats(origin, change);

CREATE TABLE copied_memory (
    origin TEXT NOT NULL,
    id INTEGER NOT NULL,
    bot_id TEXT NOT NULL,
    change INTEGER NOT NULL,
    payload TEXT NOT NULL,
    PRIMARY KEY (origin, id)
);
CREATE INDEX copied_memory_by_change ON copied_memory(origin, change);
CREATE INDEX copied_memory_of_bots ON copied_memory(origin, bot_id, id);

-- The copies made before skipped what the logs now hold: each is read again from the start, which
-- writes only what it lacks, while it goes on serving what it has. `reread` is how far that went.
ALTER TABLE origins ADD COLUMN reread INTEGER;
UPDATE origins SET reread = 0 WHERE change > 0;

-- How many batches the copy took in, which a takeover checks didn't change while it read the copy.
ALTER TABLE origins ADD COLUMN applied INTEGER NOT NULL DEFAULT 0;
