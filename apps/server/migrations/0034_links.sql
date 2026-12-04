-- The server, by key, of the thread an agent of another server started this one from, and of the
-- agent that started it.
ALTER TABLE threads ADD COLUMN parent_server TEXT;
ALTER TABLE threads ADD COLUMN started_on TEXT;
-- Where the thread went on, or came from, on another server, as JSON.
ALTER TABLE threads ADD COLUMN moved_to TEXT;
ALTER TABLE threads ADD COLUMN moved_from TEXT;

-- What the agents of other servers are to be told of the threads they started here, until it reaches
-- them.
CREATE TABLE link_notices (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    server TEXT NOT NULL,
    request TEXT NOT NULL,
    created_at REAL NOT NULL
);
