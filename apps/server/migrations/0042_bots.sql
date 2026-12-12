-- A bot is a long-lived agent with a home folder of its own and one endless chat, which is a row of
-- `threads` that names it in `bot_id` and is never listed as a thread.
CREATE TABLE bots (
    id TEXT PRIMARY KEY,
    chat_id TEXT NOT NULL,
    name TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    shape TEXT NOT NULL,
    color TEXT NOT NULL,
    time_zone TEXT NOT NULL,
    asleep_at REAL,
    woke_at REAL,
    muted INTEGER NOT NULL DEFAULT 0,
    created_at REAL NOT NULL,
    updated_at REAL NOT NULL
);

ALTER TABLE threads ADD COLUMN bot_id TEXT;
