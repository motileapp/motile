-- The pages a bot keeps. Each one's program is `pages/<slug>.oui` in the bot's home folder; `state`
-- is what the user left it in.
CREATE TABLE pages (
    id TEXT PRIMARY KEY,
    bot_id TEXT NOT NULL,
    slug TEXT NOT NULL,
    title TEXT NOT NULL,
    description TEXT NOT NULL DEFAULT '',
    updated_at REAL NOT NULL,
    updated_by TEXT,
    version INTEGER NOT NULL,
    state TEXT,
    UNIQUE (bot_id, slug)
);
