-- The requests clients and linked servers sent once, by who sent them and the id they chose, so
-- that one sent again is answered with its reply and never run twice. `reply` is dropped once the
-- sender has it or a week on, and the row two weeks on.
CREATE TABLE requests (
    sender TEXT NOT NULL,
    id TEXT NOT NULL,
    at REAL NOT NULL,
    done INTEGER NOT NULL DEFAULT 0,
    reply TEXT,
    PRIMARY KEY (sender, id)
);
CREATE INDEX requests_by_at ON requests(at);

-- The processes the server started for its agents and helpers: the marker they carry, kept before
-- each starts, and its process group once it has, so that a server that starts again after a crash
-- stops what is still its own.
CREATE TABLE runs (
    id TEXT PRIMARY KEY,
    thread_id TEXT,
    process_group INTEGER,
    at REAL NOT NULL
);
