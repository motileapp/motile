-- Where each message the search finds is, who wrote it and when, without reading its thread: a message's
-- own row lies among gigabytes of tool calls. `ask/index.rs` writes these with the items and fills in the
-- messages from before.
CREATE TABLE message_threads (
    number INTEGER PRIMARY KEY,
    origin TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    UNIQUE (origin, thread_id)
);

CREATE TABLE item_places (
    message INTEGER PRIMARY KEY,
    thread INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    user INTEGER NOT NULL,
    at INTEGER NOT NULL
);
CREATE TABLE copied_item_places (
    message INTEGER PRIMARY KEY,
    thread INTEGER NOT NULL,
    seq INTEGER NOT NULL,
    user INTEGER NOT NULL,
    at INTEGER NOT NULL
);

-- The messages' words of one or two letters, which `item_search` can't find.
CREATE VIRTUAL TABLE item_words USING fts5(
    words, content = '', contentless_delete = 1, detail = none, tokenize = 'unicode61 remove_diacritics 0'
);
CREATE VIRTUAL TABLE copied_item_words USING fts5(
    words, content = '', contentless_delete = 1, detail = none, tokenize = 'unicode61 remove_diacritics 0'
);

-- The copied items with highlights, as `items.highlighted` marks the server's own.
CREATE TABLE copied_highlights (
    origin TEXT NOT NULL,
    thread_id TEXT NOT NULL,
    id TEXT NOT NULL,
    PRIMARY KEY (origin, thread_id, id)
) WITHOUT ROWID;

CREATE TRIGGER item_places_delete AFTER DELETE ON items BEGIN
    DELETE FROM item_places WHERE message = OLD.rowid;
    DELETE FROM item_words WHERE rowid = OLD.rowid;
END;
CREATE TRIGGER copied_item_places_delete AFTER DELETE ON copied_items BEGIN
    DELETE FROM copied_item_places WHERE message = OLD.rowid;
    DELETE FROM copied_item_words WHERE rowid = OLD.rowid;
    DELETE FROM copied_highlights WHERE origin = OLD.origin AND thread_id = OLD.thread_id AND id = OLD.id;
END;
