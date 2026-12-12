-- A group chat is the user and two or more bots of the server in one chat, a row of `threads` that
-- names it in `group_id` and is never listed as a thread.
CREATE TABLE group_chats (
    id TEXT PRIMARY KEY,
    chat_id TEXT NOT NULL,
    -- Empty while it is called by its members' names.
    title TEXT NOT NULL DEFAULT '',
    asleep_at REAL,
    woke_at REAL,
    muted INTEGER NOT NULL DEFAULT 0,
    created_at REAL NOT NULL,
    updated_at REAL NOT NULL
);

-- Its bots, in the order they answer.
CREATE TABLE group_members (
    group_id TEXT NOT NULL REFERENCES group_chats(id) ON DELETE CASCADE,
    bot_id TEXT NOT NULL,
    seat INTEGER NOT NULL,
    PRIMARY KEY (group_id, bot_id)
);

ALTER TABLE threads ADD COLUMN group_id TEXT;

-- A session is a member's: each bot of a group chat keeps one of its own there. A bot's own chat's
-- sessions are its own; a thread's have no member.
CREATE TABLE sessions (
    thread_id TEXT NOT NULL REFERENCES threads(id) ON DELETE CASCADE,
    member TEXT NOT NULL DEFAULT '',
    agent TEXT NOT NULL,
    sessions_folder TEXT NOT NULL,
    session_id TEXT,
    model TEXT,
    seen_through_seq INTEGER NOT NULL DEFAULT 0,
    pending_through_seq INTEGER,
    context_used INTEGER,
    context_window INTEGER,
    last_turn_at REAL,
    account TEXT,
    PRIMARY KEY (thread_id, member, agent, sessions_folder)
);

INSERT INTO sessions (thread_id, member, agent, sessions_folder, session_id, model, seen_through_seq,
                      pending_through_seq, context_used, context_window, last_turn_at, account)
SELECT s.thread_id, COALESCE(t.bot_id, ''), s.agent, s.sessions_folder, s.session_id, s.model, s.seen_through_seq,
       s.pending_through_seq, s.context_used, s.context_window, s.last_turn_at, s.account
FROM thread_sessions s JOIN threads t ON t.id = s.thread_id;

DROP TABLE thread_sessions;
ALTER TABLE sessions RENAME TO thread_sessions;
