-- Forks: threads that go on from another one's conversation up to one of its replies. A fork holds only
-- its own items and reads those before them from the threads `forked_from` names.
ALTER TABLE threads ADD COLUMN forked_from TEXT;
ALTER TABLE threads ADD COLUMN merging TEXT;
CREATE INDEX threads_forked ON threads(id) WHERE forked_from IS NOT NULL;

-- The session a fork's first turn goes on from, and up to where, until its own has begun.
ALTER TABLE thread_sessions ADD COLUMN fork TEXT;

-- Where each turn ended in its agent's session, which a fork of the thread at that turn goes back to:
-- `through` names the last of the turn, `before` the first of what came after it, empty once that can't
-- be told any more.
CREATE TABLE turn_marks (
    turn_id TEXT PRIMARY KEY,
    thread_id TEXT NOT NULL,
    agent TEXT NOT NULL,
    sessions_folder TEXT NOT NULL,
    session_id TEXT NOT NULL,
    through TEXT,
    before TEXT
) WITHOUT ROWID;
CREATE INDEX turn_marks_by_thread ON turn_marks(thread_id);
CREATE INDEX turn_marks_open ON turn_marks(session_id) WHERE before IS NULL;
