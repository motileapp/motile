-- The updates clients asked for while another server of the account was off, by that server's key,
-- kept until it is back and has them.
CREATE TABLE queued_updates (
    server TEXT PRIMARY KEY,
    version TEXT NOT NULL,
    queued_at REAL NOT NULL
);
