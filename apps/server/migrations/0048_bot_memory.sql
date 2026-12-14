-- Every version of a bot's memory the server has seen: MEMORY.md and memory/<topic>.md in its home
-- folder, kept here where the bot's own tools can't rewrite them. `text` is NULL where the file was
-- deleted. `added` and `removed` count the lines it has and hasn't against the version of the same
-- file before it. `by` is who changed it, as JSON.
CREATE TABLE bot_memory_versions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    bot_id TEXT NOT NULL,
    path TEXT NOT NULL,
    text TEXT,
    added INTEGER NOT NULL DEFAULT 0,
    removed INTEGER NOT NULL DEFAULT 0,
    by TEXT NOT NULL,
    saved_at REAL NOT NULL,
    restored_from INTEGER
);

CREATE INDEX bot_memory_versions_of_paths ON bot_memory_versions(bot_id, path, id);
CREATE INDEX bot_memory_versions_of_bots ON bot_memory_versions(bot_id, id);

-- The latest version of its bot's memory a session was told of, or read as it began.
ALTER TABLE thread_sessions ADD COLUMN memory_seen INTEGER;

-- The built-in routine that tidies the memory follows the server's prompt for it again.
UPDATE routines SET prompt = ''
WHERE built_in = 1
    AND prompt = 'Tidy MEMORY.md: merge the entries that say the same thing, drop the ones that are stale or no longer true, and keep it short. If it needs no change, call nothing_new.';

-- The notices other servers sent, by their keys, heard once however many times they come.
CREATE TABLE heard_link_notices (
    server TEXT NOT NULL,
    key TEXT NOT NULL,
    heard_at REAL NOT NULL,
    PRIMARY KEY (server, key)
);

CREATE INDEX heard_link_notices_by_age ON heard_link_notices(heard_at);

-- The turns of agents bots started that a journal has, by the agent's thread and the turn's id: each
-- is written once, however often it is heard of. An agent on another server is kept by its thread's
-- id there. `written` is 0 while its line is being written, at byte `offset` of the journal.
CREATE TABLE journaled_turns (
    thread_id TEXT NOT NULL,
    turn_id TEXT NOT NULL,
    written INTEGER NOT NULL DEFAULT 0,
    offset INTEGER,
    PRIMARY KEY (thread_id, turn_id)
);

-- The lines a bot's journal is yet to have, kept until they are written: of an agent of this
-- server, or of one on another, `server`, as the notice from there said. `chat_id` is the bot's.
CREATE TABLE journal_entries (
    chat_id TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    turn_id TEXT NOT NULL,
    title TEXT NOT NULL,
    server TEXT,
    outcome TEXT NOT NULL,
    summary TEXT,
    at REAL NOT NULL,
    PRIMARY KEY (thread_id, turn_id)
);

-- How the turns of agents other agents started ended, kept as they end until the journal of the bot
-- that started one has it, here or on the server the bot is on. `status` is finished, failed or
-- stopped.
CREATE TABLE journal_outbox (
    thread_id TEXT NOT NULL,
    turn_id TEXT NOT NULL,
    status TEXT NOT NULL,
    summary TEXT,
    ended_at REAL NOT NULL,
    PRIMARY KEY (thread_id, turn_id)
);

-- A thread's latest turn, found without reading every turn.
CREATE INDEX turns_by_thread ON turns(thread_id, ended_at);
